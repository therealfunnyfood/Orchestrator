# Orchestrator public API: design (revision 3)

Status: **design, revised after two reviews** (`api-review.md`: B1–B6, S1–S18, N1–N9, R1–R17,
C1–C7; then the re-review of 94e8e9d: X1, N1–N5, S1–S4 and nits, in Appendix B). Appendix A records how each item was handled. Revision 3 (2026-11-29) adds the
phone-parity releases **0.7.2b** and **0.7.3** (§8) from the user's phone decisions (§9.4–9.6).
the companion app's side is specified in `docs/phone-client-protocol.md`. The API is to be built from this
after 0.6.8 ships. The phone app (§7) stays design-only, inside the companion app, and nothing about it
gets built without the user's go-ahead. Written 2026-11-29.

## TL;DR

Orchestrator gets a small, versioned API at `/api/v1` that programs you pair can use:
The companion app, scripts, a Stream Deck, a Telegram bot. You pair each program in the window and
compare a fingerprint. It gets its own key and only the permissions you tick, per
workspace. The API never trusts the shared token or an agent's MCP secret, so 0.6.7's rule
holds.

The design assumes any key stored on the PC can be used by an agent. So programs on the PC
can read, stop, tidy up and (with a warning) chat. Anything that approves, resumes or hides
an alert needs a Face ID signature from your phone over values the phone checked itself.

Reconnecting works the way the companion app does it: whole snapshots with a `rev`, plus "messages after
id X" per thread, with no extra log to store.

**Recommendation:** three small releases. 0.7.0 is a security refactor with no new routes.
0.7.1 adds pairing, reads, stop, tidy-up actions and chat. 0.7.2 adds phone-signed
decisions, which matches what the companion app can do today. Settings, spending and admin stay in the
window until someone needs them. The current the companion app routes keep working unchanged.

## What you could do with it

- **Stream Deck:** a button showing how many things need you, red when one is urgent; a kill
  switch button; a "show Orchestrator" button.
- **"Hey Siri, stop the business":** as a companion-app phone, the kill switch goes on. Turning it back
  on asks for Face ID.
- **The companion app by voice:** "What needs me?" reads the Needs you list. "Approve the mug listing"
  reads you the one-line summary, then asks for Face ID.
- **A Telegram bot or a script** that chats with your threads (you're warned at pairing that
  an agent on the PC could use it too).
- **Home Assistant:** a lamp turns orange when a deadline is at risk.
- **A nightly script** that saves your usage numbers.
- **Later, if you say go:** the companion app on your phone showing all your workspaces and
  chats, the same as the PC (§7).

---

# Technical design

## 0. Ground rules

From HANDOFF.md ("Security model", "Decisions and their reasons", "Phone signing"):

1. **Agents hold the shared HTTP token and their own MCP session secret.** Neither ever
   authorises anything on `/api/v1`.
2. **Agents run as the same Windows user.** So **every key on the PC is treated as usable by
   an agent** (review S2, C3). DPAPI and the TPM don't change that; only a different device
   does. That's why everything that approves, resumes, hides an alert or speaks with the
   user's "you" privileges needs a **phone** signature: a Secure Enclave key behind Face ID.
   (Since the user's tab decision, §9.7, the companion app tab asks for Face ID once per tab
   session rather than per signature; the API never assumed either, §8 0.7.2b.)
3. **An approval records the hash the user saw**, and a phone signs only values it built
   from typed fields and checked itself. That's the companion app's pitfall 6 (the companion app's connection design
   §3, §5), and it's what closes the fake-server attack (§1.6).
4. **The window stays the only place to enrol, widen scopes or administer.** Settings and
   spending stay window-only until 0.7.3, which allows them only as Face ID phone intents
   (the user's decision, §9.6; §8).
5. **The audit log is append-only and hash-chained, and secrets are redacted everywhere**,
   on read as well as on write (§3.9). Every v1 write is logged with `via=client:<fp>`.
6. **Business mode makes no outbound calls of its own.** v1 adds none; webhooks are cut.

**The rule that sorts every route: stopping is easy, going is signed.** Pausing, the kill
switch going on, stopping a turn and revoking a client are always allowed. Resuming,
approving and hiding an alert need a phone.

### 0.1 Sources

The companion app sources are read-only, at HEAD 3810d91, as summarised in the companion app's
connection design (a private doc, not in repo). "WIRE" means the companion app's wire spec (also private).

| This design | The companion app source | Taken |
|---|---|---|
| §1.6 intents, one labelled route per verb | connection design §3, §6.2; design 13 §6.3; `business-tab.md` | typed fields, labelled strings, the current hash only, the phone never signs a server string |
| §1.4 length-prefixed labels | WIRE §1, §2, §9 | `lp()`, `\0`-ended labels from a fixed set, strict DER, no keying on signature bytes |
| §1.7 replay | design 15 §4.1 R1/R3; redteam1 M1; approval-mirror §B.4, redteam LOW-4 | start + 1 s rule, a 15-minute nonce cache, grants ≤ 120 s, mark used before running |
| §1.7 lockout | front R1 (b3e60cd) | mark suspect, but always let a valid proof through; never trust `X-Forwarded-For` |
| §4 resume | connection design §4; `bridge.py` (turn_id, per-turn seq, snapshots plus rev) | resume by id, not cursor |
| §1.3 fingerprints | qr-pair.md §1.2; reviewer-pair.md | 50 bits over the client's own fresh key, computed on both ends |
| §1.3 announcement | reviewer-pair.md R16-2 | a new pairing is announced on a channel that's never muted |
| §5.2 key per domain | connection design §3 ("separate SE key") | one key per protocol |
| §8 Later-A (deferred) | WIRE §3; design 17 §5.2 (the long-lived CNG host key is **Remote's**); qr-pair-hubkey.md (`hk` in the QR comes from here, not QR v2); design 13 §4 | QR pairing, host key, session channel |

**Not the companion app's, and labelled as Orchestrator's own:** scopes; request signing for reads; the
idea of an on-PC gateway client (§5.1).

## 1. Clients and auth

### 1.1 The client record

It's stored in `state.json → clients[]`:

```json
{
  "id": "c_7Q2M9K",
  "name": "Stream Deck",                      // typed by the user in the window (S14)
  "read_key": "<b64 X9.63 P-256>",             // on the PC; request auth, no prompt
  "sign_key": "<b64 X9.63 P-256>" | null,      // a phone's Secure Enclave key; intents only
  "fingerprint": "8G330-F4H78",                // of sign_key if present, else read_key
  "grants": {"orchestrator-09525dbb": ["read", "stop", "act"], "*": ["status"]},
  "created_at": 1795887000, "last_used_at": 1795890000,
  "suspect_since": null, "revoked_at": null
}
```

- Orchestrator stores **public keys only**. A private key never touches Orchestrator's data.
- `read_key` and `sign_key` **must differ** (R2). Pairing refuses a bundle where they're the
  same.
- `chat_intent_only` (0.7.2b, window-only): request-auth chat writes from this client answer
  `401 intent_required` (§8, 0.7.2b).
- A revoked id or key can't be enrolled again.
- `last_used_at` is updated at most once a minute.
- **There are no shared-secret (HMAC) clients** (B6). To verify an HMAC the server must keep
  the secret, which makes a second copy that agents can read in state.json and adds nothing
  over an on-PC key. Stream Deck plugins, Home Assistant and Python can all sign P-256.
- **Legacy phones** (enrolled for `/api/business`) are listed in the same Clients pane but
  stay **legacy-only**. Their key signs only the `legacy-prefix|…` strings on the legacy
  routes, never v1 (R2, §5).

### 1.2 Scopes

Scopes are granted per workspace (S4). `"*"` means all workspaces, including ones added
later.

| Scope | Plain meaning | Needs | Release |
|---|---|---|---|
| `status` | counts only: paused?, busy?, Needs you count and urgency, minutes, usage %, app version | — | 0.7.1 |
| `read` | everything the window shows (secrets redacted) | — | 0.7.1 |
| `stop` | stop things: pause on, kill switch on (its workspaces only), stop a turn, turn the phone feed or phone decisions **off** | — | 0.7.1 |
| `act` | tidy-up on ordinary items: Needs you pin/unpin/step/snooze/done/dismiss on entries that **aren't alerts**, add a file to a manual task, digest now, test notification, show the window, refresh usage | — | 0.7.1 |
| `chat` | send, edit, answer an agent's question, queued messages, a new thread (default model) | the pairing warning (§1.3); **granted per workspace only, never `"*"`** (S3) | 0.7.1 |
| `decide` | approve or reject (single and batch), revise, resume or unpause, manual done, inbox, alert Needs you actions, resolve, and "you" chat; from 0.7.2b also permission prompts (Allow / Deny) and the app-wide kill switch off | a `sign_key` (phone), and the workspace's phone-decisions switch on ("Allow approve / reject from paired phones"; business workspaces only in 0.7.2, **every workspace kind from 0.7.2b**, §8) | 0.7.2 / 0.7.2b |
| `settings` | change allowlisted settings (busy mode, digests, notifications, schedules, a thread's model) and answer agents' setting requests for them (schedules also need `chat` in that workspace) | a `sign_key` (a phone signature per change, behind the tab's Face ID), and the "Allow settings changes from paired phones" switch on (§8, 0.7.3) | 0.7.3 |
| `spend` | change the budget, capacity gates, plan/API mix and line money limits | a `sign_key` (a phone signature per change, behind the tab's Face ID), and the "Allow spending changes from paired phones" switch on (§8, 0.7.3) | 0.7.3 |

- Every scope implies **`status`** only, not `read` (S5).
- **Only scopes the running release implements can be ticked** (S17). In 0.7.1, `decide`
  isn't offered.
- `admin` **never exists in v1** (C6, §3.8). `settings` and `spend` arrive in 0.7.3, as
  phone intents only (the user's decision, §9.6).
- **The phone-decisions switch gates v1 too** (S4). Turning it off stops v1 decisions in
  that workspace at once, and it can always be turned off over the API with `stop`. It can
  only be turned on in the window. In 0.7.2 it exists for business workspaces only; from
  0.7.2b every workspace kind has it, off by default (§8, 0.7.2b, "The decisions switch in
  every workspace").
- **Alert entries** (S6) are Needs you entries that are `priority: urgent`, or whose source
  is a payment, deadline risk, usage gate, budget or kill switch. Hiding one (done, dismiss,
  snooze) needs `decide`.
- **"You" privileges** (B1): a v1 message or answer from a client **without** a phone
  signature is recorded with `origin: "client:<fp>"`.
  - It isn't treated as `"you"`: it **doesn't** run in a paused business workspace, and the
    agent sees "(via <client name>)".
  - A message whose `chat` intent a phone signed (§1.6) gets exactly the window's `"you"`
    behaviour.
  - `resolve` is a USER_OP, so it needs a phone signature too.

### 1.3 Pairing (in the window only; QR for phones from 0.7.3)

Pairing starts in the window, and its authority step is always the window's Allow (step 5).
How the challenge reaches the program and how the bundle comes back is either **paste**
(0.7.1, every kind, the steps below) or, for *Phone (companion app)* from 0.7.3, a **QR code
the phone scans** (§1.3.1). QR pairing needs no new listener: the scan goes over the companion app's
existing link, and the bundle comes back on a loopback route that grants nothing. Later-A's
QR (a host key, a session channel and a listener the phone reaches) is a different design and
stays deferred (B5, C4).

1. **Start.** You click **Settings → Clients → Pair a client**, type a name (S14) and pick:
   *Program on this PC* or *Phone (companion app)*.
2. **Challenge.** The window shows `orch-pair:v1:<install_id>:<challenge>`.
   - `install_id` is 16 random bytes, made once per install, in Crockford base32.
   - `challenge` is 10 random Crockford characters.
   - The challenge is valid **10 minutes**, one at a time (N7). In paste pairing it isn't a
     secret, only freshness (the webview shows it, so agents can read it). Still, it's
     delivered straight to the pairing view (`evaluate_script` into that window), never
     broadcast on the hub, logged or stored (B3). **In QR pairing (§1.3.1) it is kept from
     agents as far as the PC allows** (never in the webview), because there it also gates
     the pre-auth route; nothing there depends on it staying secret.
3. **Bundle.** The program makes fresh keys and returns
   `{"v":1, "dev", "read_key", "sign_key"?, "pop_r", "pop_s"?}` with
   `pop_x = ECDSA(key_x, "orch/v1 enroll-pop\0" ‖ lp(install_id) ‖ lp(challenge) ‖ lp(dev) ‖ lp(read_key) ‖ lp(sign_key or ""))`.
   - **Phone (companion app):** the companion app desktop makes `read_key` on the PC. The phone makes a
     **fresh** Secure Enclave `sign_key`, which is not its legacy business key (R2), and
     signs `pop_s` with Face ID. The companion app desktop assembles the bundle.
   - Unknown fields refuse the bundle (R8). So do a wrong challenge, an expired challenge, or
     equal keys.
4. **Fingerprint.** Orchestrator computes the 50-bit fingerprint (the first 50 bits of
   SHA-256 of the X9.63 key, Crockford, `XXXXX-XXXXX`, vector `1V9TD-AWNFZ`) of the
   `sign_key`, or of the `read_key` if there's none. The program (or phone) shows the
   fingerprint of **its own** key, computed locally. For a program on this PC, the window
   shows the computed one and you compare them. **For a phone it never shows it**
   (review-072a-rr1): you type what the phone shows into the native Allow dialog (step 5),
   so the PC's screen never offers a fingerprint to copy. A fresh key plus a 10-minute
   window is what makes 50 bits enough (reviewer-pair.md: "conditionally").
5. **Scopes and Allow.** You tick scopes per workspace.
   - Any on-PC client offered `chat` shows: *"Any agent on this PC could use this program's
     key to send messages in your threads. They won't count as you: they can't run in a
     paused workspace. Agents can ask other workspaces for work, within the cross-workspace rules you've set, so a chat grant on one workspace can reach into others that way."* (This follows the user's decision to allow it, §9; S3.)
   - Allow is an IPC op, `client_enroll_confirm`, added to the protected list.
   - **From 0.7.2, when `decide` is ticked**, Allow is a **native** Win32 dialog, not a
     WebView button (S15; the companion app H2), and **you type the fingerprint your phone shows**
     into it (review-072a: a button press can be faked by moving focus, enabling or
     moving windows, and a shown fingerprint can be overlaid). It trusts nothing another
     process on the desktop can change: not focus, not enabled state, not position, not
     window text.
     - The dialog **never shows** the expected fingerprint. It names the client and the
       workspaces, and asks for the 10 characters on the phone (case, dashes, `O`/`0`
       and `I`/`L`/`1` don't matter: Crockford).
     - The entry is the dialog's **own window class**, not an EDIT, so no `WM_SETTEXT`,
       `WM_PASTE`, `EM_REPLACESEL` or UIA Value pattern can fill it. What's typed is
       kept inside Orchestrator, never in a window's text. A character is added (or
       Backspace erases one) **only** from a `WM_KEYDOWN` for which
       `GetCurrentInputMessageSource` reports `deviceType == IMDT_KEYBOARD` and
       `originId == IMO_HARDWARE`; keys, not characters, so `WM_CHAR`, `WM_IME_CHAR` and
       `WM_UNICHAR` are dropped. `IMO_INJECTED` (ordinary SendInput), `IMO_SYSTEM` and
       `IMO_UNAVAILABLE` (a message sent or posted by another process) never type
       anything. (Input from a process with the UIAccess attribute also counts as
       `IMO_HARDWARE`: see §1.8.)
     - **Keystroke redirection** (review-072a-rr1): an agent chooses when the dialog
       opens, so it could open it while you type a line it dictated in chat. So focus
       starts on **Cancel**, which is also the default button; keys type nothing, and the
       entry is cleared, until the dialog has been active and the entry focused for **1
       s**; every re-activation (`WM_ACTIVATE`) and every focus of the entry
       (`WM_SETFOCUS`) clears it and restarts that second; deactivation stops typing.
       **Enter in the entry does nothing.** Only a hardware click focuses the entry. You
       click into the box, type, then click Allow with the mouse or touchpad.
     - **Allow acts only on your own click** (review-072d: any process can press an
       ordinary button and move focus into the entry, so after the 1 s gate your own keys
       were all an agent needed). Allow is its own window class, not a BUTTON and not a tab
       stop, so `BM_CLICK`, `WM_COMMAND` (IDOK or its id), Space, Enter and UIA Invoke do
       nothing. It submits only on a button-down and then a button-up on itself for which
       `GetCurrentInputMessageSource` reports `IMDT_MOUSE` or `IMDT_TOUCHPAD` and
       `IMO_HARDWARE` (the keys' check, for the pointer; touch and pen are refused).
       Moving, resizing, showing or hiding the dialog, the entry, Allow, the warning or the
       status line clears the entry and restarts the second, so a window slid under your
       pointer has nothing typed in it.
     - **Covered counts as moved** (review-072a-rr3: a click-through topmost window from
       another process could show its own prompt over the dialog while your real keys and
       click went through to it). The dialog is covered when a visible window of another
       process that DWM doesn't report as cloaked overlaps it (anywhere above it in
       z-order), or when the dialog or one of its own windows is hidden, layered
       (`WS_EX_LAYERED`), click-through (`WS_EX_TRANSPARENT`) or given a window region;
       anything the system can't tell counts as covered. It's checked every 100 ms, on
       each key and on Allow's button-down and button-up. Covered clears the entry, restarts
       the second and says "Something is covering this window" on the status line; Allow
       acts only if nothing covered the dialog in the last second. This process's own
       windows don't count. The title, warning and status line ignore other processes'
       `WM_SETTEXT`.
     - **A submit enrols only if the typed
       text matches the bundle's fingerprint**, compared in constant time. Anything else
       says "That isn't this pairing's fingerprint" and enrols nothing. Only that match
       creates the proof (`HardwareAllow`) that `client_enroll_confirm` needs to grant
       `decide`, for that exact fingerprint.
     - The dialog closes after 10 minutes (the challenge's life). Cancel, Escape and
       closing it enrol nothing.
     - Physical-input spoofing (a HID device the agent controls) remains, as it does today.
       So does an on-screen keyboard: it's injected input, so it can't type here.
6. **Announce** (R9). Every new client is announced at once as `client_enrolled {name, fp}`
   to **all** clients, an urgent toast, and the user's phone push. **This announcement
   ignores busy mode, digests and push rate limits.** It's also an audit line,
   `CLIENT_ENROLLED`.
7. **Revoke.** You revoke in the window, or a client revokes itself with
   `DELETE /api/v1/clients/me`. Its open streams close at once.
   - `client_revoked` goes to the revoked client's own stream before it closes, so a relay
     (the companion app desktop) drops whatever it holds for that client: push token, approver id,
     cached keys (R17). Any later correctly signed request from a revoked client gets
     `401 revoked_client` (from 0.7.2b, one with a bad signature gets the same
     `401 bad_signature` as an unknown id: §1.6 check order).
     Relays must treat that reply the same way and drop the client, in case they missed
     the event.
   - **Replace:** a new client can be marked as replacing an old one. The old one stays live
     until the new one first authenticates, then goes in a single write (qr-pair.md §3.5).
     **Not built yet** (checked at 8758005: no Replace in `src/`); until 0.7.3 a re-pair adds
     a new client and you revoke the old one by hand. Built in 0.7.3 with QR pairing, for
     both paths:
     - You pick it in the pairing view: for *Phone (companion app)*, when a live v1 phone
       client exists, the view asks **Replace "<name>"** (the default when there's exactly
       one) or **Add another**. The choice is kept on the pending pairing (memory only), and
       the native Allow dialog names it ("Replaces <name>"). The target must be a live,
       not revoked v1 client of kind `phone`; that's checked again at Allow.
     - At Allow the new client is stored with `replaces: <old id>` (in state.json only while
       set). Its grants are ticked fresh (the view pre-fills the old client's); `decide`
       still needs the typed fingerprint.
     - The new client's **first request that authenticates** revokes, in one state write,
       the old client and every other client still carrying the same `replaces` (tries that
       never connected), and clears the new one's field. The old client gets
       `client_revoked` and its streams close; audit `CLIENT_REPLACED old=<id> new=<id>`.
     - A new client that never connects leaves the old one working; a later Replace of the
       same old client still works. Replace never leaves you with no working phone. So **the
       phone and the companion keep the old client's keys** (`orch_sign_key`, `read_key`)
       until the new client's first request authenticates, and delete them only then
       (review-qr LOW 5).
     - The target is bound into the native Allow dialog like the grants (§1.3.1, "After
       the bundle is held").
     - **A lost or stolen phone is revoked at once** (phone-client-protocol §2.1), not replaced:
       Replace keeps the old client live until the new one connects.
8. **Edit access** (Unreleased). **Settings → Clients → Edit access** on a paired client opens
   the same tick grid, pre-filled with its grants. It uses the window-only IPC op
   `client_set_grants {id, grants}`: no HTTP route, MCP tool or agent path reaches it.
   - Grants go through the same `check_grants` as step 5: no `chat` on `"*"` (S3), and
     decide/settings/spend only for a client with a phone's key.
   - Taking a power away applies at once, including on open event streams: each event is
     filtered by the client's grants at that moment.
   - Adding `decide`, `settings` or `spend` to a row that didn't have it opens the native
     Allow dialog, as at pairing. The phone's fingerprint must be typed with hardware keys,
     and the dialog's grants must be exactly the ones saved.
   - A client whose enrolment has no `allow=native` (paired by paste without these scopes,
     or before 0.7.2) can't gain them this way. Its fingerprint is shown in the window, so
     typing it proves nothing about the phone (C3). It must be paired again by QR. Other
     scopes, chat included, need what pairing by paste needs for them: the window's click.
   - Each change writes `CLIENT_GRANTS <id> fp=… keys=… by=user[ allow=native] name=… was=…
     grants=…`. At startup the **last** `CLIENT_ENROLLED`/`CLIENT_GRANTS` record for an id
     must bind its current grants (§1.8). So a power the window took away can't come back by
     editing state.json.
   - **All permissions** ticks every box the client kind allows: every scope except chat on
     All workspaces, and chat plus every scope on each existing workspace.
     - For a phone, it also offers one in-page confirm listing the phone switches that are
       still off: Phone decisions, plus the settings and spending switches per workspace and
       app-wide.
     - Confirmed switches go through the existing window-only setters once the grants are
       saved. The grants still take one native Allow, not one per workspace.
   - A workspace added later needs its own tick (chat is per workspace). The phone's
     `decisions_off` and missing-`chat` 403s name the workspace and both fixes; the codes
     are unchanged.

### 1.3.1 QR pairing for phones (0.7.3, design)

The user's words (2026-11-29, as relayed): pair the Orchestrator tab "with a QR code, like
The companion app does" (§9.13). It replaces the two copy-and-paste steps of *Phone (companion app)* (the
line into the companion desktop app, the bundle back into the window). **It changes nothing
about who decides:** the native Allow with the typed fingerprint (step 5) is still the only
thing that enrols, and for a QR pairing it's required for **every** grant, not only
`decide`.

**Threat model, in two lines.** An agent on the PC can script the webview, read the shared
token, MCP secrets and every file the user can, and may get past screen-capture exclusion.
Someone off the PC may photograph the screen. Neither may enrol a client, or swap the
phone's key for theirs, without the user typing the fingerprint their own phone shows.

**What you do**
1. Settings → Clients → **Pair a client**, a name, **Phone (companion app)**, **Show QR code**
   (and Replace or Add another, step 7).
2. A native window shows the QR. In the companion iPhone app: Orchestrator tab → **Pair** →
   scan it. The phone asks Face ID, then shows its fingerprint: "Type this on your PC".
3. When a bundle arrives, the QR window stops showing the code and says **"A device answered
   this code. Your phone should now show a fingerprint. If it doesn't, Cancel."** It can't
   know the device was your phone (review-qr MED 1), so it never says so. The pairing view
   shows the device's name. You tick scopes per workspace, click Allow, and the native Allow
   dialog opens: you click into the box, type the 10 characters your phone shows, and click
   Allow.
4. The phone says "Paired" once the companion's first request authenticates (step 7's
   Replace happens then).

**What the QR carries: the pairing line, unchanged** (agreed with the companion app, 2026-11-29)
- `orch-pair:v1:<install_id>:<challenge>` (50 characters): `install_id` the 26 Crockford
  characters of step 2, `challenge` 10 fresh Crockford characters, the same generator and
  the same 10-minute life. Encoded in byte mode, error correction M, QR version 4 or lower.
  Parsers full-match `^orch-pair:v1:[0-9A-HJKMNP-TV-Z]{26}:[0-9A-HJKMNP-TV-Z]{10}$` and
  refuse more than 64 characters.
- **Nothing else:** no host, port, PC name, expiry or fingerprint.
  - No host or port: the phone has no route to the PC; the scan goes over the companion app.
  - No PC name: an unauthenticated label in a code is a phishing lever. The phone names
    the PC from its own the companion app pairing (the companion the scan travels to).
  - No expiry: Orchestrator enforces the life; a phone clock adds nothing.
  - No fingerprint: it's of the phone's key, which doesn't exist until after the scan, and
    the PC never offers a phone's fingerprint (step 4).
- So the bundle, its `enroll-pop` strings and every vector stay exactly as they are; the QR
  is only a new way to carry the line, and the line is never in the webview (below).

**The QR window** (native code, a sibling of `native_allow`: `src/native_qr.rs`)
- Opened by the IPC op `client_enroll_begin` with `qr: true` (window-only: `WindowAlways`
  in `IPC_COVERAGE`). **`qr: true` is refused for *Program on this PC*** ("QR pairing is for
  phones"): such a program pairs by paste. The **challenge is made and kept in native code's
  memory**: the op returns to the webview only `{offer: "qr", expires}`. It's never in the
  webview, the hub, an event, a log, the audit, state.json, the clipboard or a toast.
- **Excluded from capture before anything is drawn** (review-qr LOW 3): the window is
  created **hidden** (no `WS_VISIBLE`), then `SetWindowDisplayAffinity(hwnd,
  WDA_EXCLUDEFROMCAPTURE)`, then `GetWindowDisplayAffinity` must read it back, and only then
  is it shown. If either fails, it's never shown with a code: it says "This PC can't hide
  the code from screen capture: use paste pairing", and the offer is dropped (fails closed).
- The QR and the text form are **painted from memory in `WM_PAINT`**: no child control holds
  them, the window text is only the title, and UIA sees no value. Other processes'
  `WM_SETTEXT` is ignored, as in the Allow dialog.
  - **Every `WM_PAINT` reads the affinity back first** and paints blank (and drops the
    offer) if it isn't `WDA_EXCLUDEFROMCAPTURE` any more.
  - **`WM_PRINT` and `WM_PRINTCLIENT` paint blank** (that's what `PrintWindow` without
    `PW_RENDERFULLCONTENT` sends).
- **Hidden** (painted blank with "Restore this window to show the code") while minimised or
  while the session is locked (`WM_WTSSESSION_CHANGE`).
- **At the first valid bundle** it stops painting the code for good and shows "A device
  answered this code. Your phone should now show a fingerprint. If it doesn't, Cancel."
  with a Cancel button (which ends the pairing). The **challenge stays in memory until the
  pairing ends**, because a second bundle is checked against it (and burns the offer).
- **Closed, and the challenge forgotten,** when the pairing ends: enrolment, a burn, expiry,
  Cancel or close, a new pairing start, and when the app exits.
- No input means anything to it except Cancel, close and **Show the code as text**. None
  of them can enrol, so they don't need the Allow dialog's hardware checks.
- **One live code at a time** (a new start replaces the old one, as in N7), and at most 5
  QR offers in 10 minutes, so a script driving the webview can't keep popping windows; after
  that the view says "Too many pairing codes: wait a few minutes".
- Capture exclusion is **defence in depth, not the guarantee**: some capture paths may still
  see the window, and an agent that writes this process's memory reads it anyway. Nothing
  below assumes the code stays secret. **Build-time probe** (L2, hidden desktop, each one
  must get no code): `PrintWindow` with flags `0`, `PW_CLIENTONLY` and
  `PW_RENDERFULLCONTENT`; `BitBlt` from a screen DC and from the window's DC;
  Windows.Graphics.Capture; DXGI desktop duplication; the Magnification API
  (`MagSetWindowSource` with `MagSetImageScalingCallback`). The results go in `docs/qa/`;
  a path that sees the code is a finding, not a blocker (the guarantee doesn't rest on it).

**Lifetime: 10 minutes, one clock** (the companion app's brief offered 180 s or 10 minutes)
- The code is valid the challenge's 10 minutes (`CHALLENGE_TTL_S`), and the Allow dialog
  closes at the same moment, as for paste pairing.
- Why not 180 s: in the companion app a QR holder could pair once the user clicks Allow, so its time on
  screen bounds a real risk. Here the code grants nothing (below), so a shorter life only
  shortens a denial of service, while a second clock (scan by 180 s, Allow by 600 s) adds a
  state and its tests. The code's time **on screen** is short anyway: it stops showing at
  the first answer, on minimise and on lock.

**The scan path** (phone → the companion app → companion → Orchestrator; the companion app's half in
phone-client-protocol §2)
1. The phone's scanner sends `orch-pair:` codes only to the Orchestrator pair sheet, and
   sends `{install_id, challenge}` to the companion over the companion app's E2E channel. For a typed
   code (below) it sends `{challenge}` alone.
2. The companion reads `install_id` from `GET /api/v1/pairing` (below). A scanned
   `install_id` that differs is refused ("This code is from a different PC"). It makes a
   fresh `read_key`, picks `dev`, keeps both for this attempt, and sends
   **`{install_id, read_key, dev}`** back (review-qr LOW 2).
3. The phone checks what it got: for a scanned code, `install_id` must equal the one it
   scanned (else it stops); for a typed code it takes the companion's. `dev` must fit its
   charset, and `read_key` must be a P-256 point different from the phone's own key. It makes
   `orch_sign_key` and signs `pop_s` with Face ID over that `install_id`, the challenge it
   scanned or you typed, and the `read_key` and `dev`. It shows its own fingerprint and sends
   `{sign_key, pop_s}`.
4. The companion signs `pop_r` (it covers `sign_key`, so it comes last), assembles the v1
   bundle and posts it to the route below. It **keeps the exact bundle it sent** and resends
   those bytes on any retry. A new `read_key` or `sign_key` for the same code is a second
   device and burns the offer.

**The delivery route: `POST /api/v1/pairing`** (pre-auth, loopback, grants nothing)

the companion app's ask: no secret an agent can read. It needs none. Its only power is to put a bundle
into the one live QR pairing, where it waits for the native Allow; whoever posts it, only
your typed fingerprint enrols it. Holding a bundle isn't a safety-critical action;
enrolling is, and that stays the IPC op `client_enroll_confirm` plus the native dialog
(rulebook rule 6: nothing safety-critical over HTTP).
- Body `{"bundle": {…}}`, the v1 bundle (step 3) and nothing else; unknown fields refused;
  at most 4 KiB. It never takes or answers to the shared token, an MCP secret, `Authorization`
  or `Orch-Intent` (the `v1_refuses_agent_credentials` harness covers this route).
- **The proof is the pops.** The bundle counts only if both pops verify against the live QR
  pairing's `install_id` and challenge (`check_bundle`, unchanged), which proves the poster
  had the code. The request carries no challenge or reference to it.
- **The same device is the same three values** (review-qr LOW 1): a verified bundle is a
  resend when its `dev`, `read_key` and `sign_key` equal the held bundle's, whatever its
  signature bytes. Signature bytes are never compared: ECDSA signatures can be altered and
  still verify (low-S isn't required, §1.4), and a restarted companion may sign again.
- Answers (all but `410` and `503 busy` need the pops to verify):
  - **first valid bundle** → the pairing **holds** it: `202 {"state":"waiting"}`. The QR
    window stops showing the code and says a device answered (above), and the pairing view
    gets, by `evaluate_script`, what `client_enroll_bundle` returns today. Audit
    `PAIR_QR_ANSWERED dev=<dev>`.
  - **a resend** (same three values) → the pairing's state, `{"state": "waiting" |
    "enrolled" | "cancelled" | "contested" | "expired"}`. The companion polls this way, every
    3 s. An end state is kept 60 s after it's reached, so the companion hears it; then `410`.
    - **`enrolled` also carries the new client's id** (the companion app's gap in the frozen spec,
      adopted 2026-11-29): ids are random (`new_client_id`, `src/api/clients.rs:133`), and
      the companion needs it as `client=` in its first `Orch-Sig` request (§1.5). Example:
      `200 {"state":"enrolled","client":"c_7Q2M9KX4"}`. It's safe: only a resend of the held
      bundle, whose pops verified, reaches this answer, and client ids aren't secret (every
      signed request carries one). **Only `enrolled` has `client`**; `waiting`, `cancelled`,
      `contested` and `expired` are unchanged, and so are the uniform `410` answers.
    - It's a plain response field, not part of any signed string, so **no new vector** is
      needed: the bundle, the pops and every label stay as they are.
  - **a different valid bundle** (any of the three differs) while one is held → the offer
    **burns**: `409 offer_contested` to this caller, `contested` to the first, and the
    window says "Pairing cancelled: a second device used this code. Someone may have seen
    it. Start again." Audit `PAIR_QR_CONTESTED`, and the urgent toast says the same (no code
    in it). Two answers mean the code leaked.
  - **anything else** (no QR pairing live, a paste pairing live, expired, wrong install,
    pops that don't verify, a phone bundle without `sign_key`) → `410 offer_gone` "no
    pairing is waiting for this code", the same answer for all of them, so a caller without
    the code learns nothing. It doesn't touch the offer.
- **No lockout, no rate limit on good bundles** (review-qr MED 2: one app-wide bucket let any
  local process keep the real companion out):
  - **A bundle whose pops verify is never refused** for load or rate: it gets one of the
    answers above.
  - **CPU is capped by concurrency**, not by a count: the strict parse runs first (cheap,
    at most 4 KiB), then at most **2** pop checks run at once. A request that waits more
    than 2 s for a slot gets `503 busy` with `Retry-After: 1`, which locks nothing out: the
    next try competes again. The companion retries on `503`.
  - **Only failures are counted** (bundles that parse but don't verify): 50 in 10 minutes
    raise one Needs you heads-up an hour, "Something on this PC is sending pairing bundles
    that don't match a code", and change nothing else.
  - Guessing stays hopeless without a limit: two P-256 verifies take well under a
    millisecond, so 2 at a time is at most a few thousand guesses a second, about 2^22 in 10
    minutes (estimated), against a 50-bit challenge: odds of about 1 in 2^28 per offer.
- **`GET /api/v1/pairing`** answers `{"install_id"}` only (public: it's in every signed
  string). It says nothing about whether a pairing is live.
- **No auth, by exact match only** (review-qr LOW 4): these two are the only v1 routes that
  skip request auth, and they skip it by an exact match of method and path (`GET` and
  `POST`, `/api/v1/pairing`, no trailing slash, case as written), checked **after** the
  Host and Origin checks (`src/api/v1.rs:187-195`) and before the route lookup's auth
  branch (`:225`). Any other method or spelling goes through normal auth. Test: a table of
  near misses (`/api/v1/pairing/`, `/api/v1/Pairing`, `/api/v1/pairing/x`, `PUT`, `DELETE`,
  `/api/v1//pairing`, a percent-encoded letter) gets the ordinary auth answer, and a bad
  Host or any Origin is refused on both routes. Mutation: a prefix or case-insensitive
  match fails that test.
- **Paste and QR don't mix.** While a QR pairing is live, `client_enroll_bundle` (paste)
  refuses ("this pairing takes the phone's scan"); while a paste pairing is live, the route
  answers `410`.

**After the bundle is held: steps 4–7, with one change**
- The window never shows the phone's fingerprint (step 4).
- **A QR pairing enrols only through the native Allow with the typed fingerprint, whatever
  is ticked** (paste keeps 0.7.2's rule: the dialog is needed for `decide`). The bundle came
  from off the PC, so no click in the webview may enrol it. The dialog names the client, the
  scopes it gets per workspace, and "Replaces <name>" when set.
- **The Replace target is bound like the grants** (review-qr LOW 5): it's passed in the call
  that opens the dialog, shown in it, and carried in the `HardwareAllow` the dialog returns,
  with the fingerprint and the grants. `client_enroll_confirm` refuses if the target it's
  given (or the pending pairing's) differs from the one in the `HardwareAllow`, so a script
  can't switch which phone gets replaced after you saw the dialog. This applies to paste
  pairing's Replace too.
- A typed mismatch enrols nothing and you may retype. Closing the dialog enrols nothing.
  Cancel in the pairing view ends the pairing (`cancelled` for the companion), and so does
  the 10 minutes running out (`expired`).
- **Single use:** the code is gone after enrolment, a burn, a cancel, expiry or a new start.
  A new pairing always gets a new challenge.

**Never logged.** The challenge, the QR text and the text form go nowhere but the QR
window's paint and the pop check. **No hash or short reference of the challenge** is
logged either: it's only 50 bits, and 32 bits of its hash in an agent-readable audit would
shrink a guess to about 2^18. Audit lines carry `dev`, the state and, after Allow, the
existing `CLIENT_ENROLLED` (with the fingerprint, as today). The route logs no body. Tests
scan the audit, the app log, state.json, every event and every toast for the challenge.

**Manual code** (when the camera can't read the screen)
- **Show the code as text** in the QR window paints the same challenge in a shape that
  can't be mistaken for a fingerprint (review-qr LOW 7): **`ORCH-XXXX-XXXX-XX`** (groups of
  4, 4 and 2, with the prefix), where a fingerprint is always `XXXXX-XXXXX`. You type it in
  the pair sheet's **Type a code** (Crockford: case, dashes, spaces, `O`/`0` and
  `I`/`L`/`1` don't matter; the `ORCH-` prefix is optional). The companion fills
  `install_id` (scan path step 2); the rest is the QR path. No copy button: the clipboard is
  readable by every program and Windows keeps a history.
- They're worded apart too: "Pairing code: type this on your phone" on the PC, "Fingerprint:
  type this on your PC" on the phone. Typing the pairing code into the Allow dialog just
  doesn't match.
- Paste pairing (steps 1–7) stays as it is, for programs on this PC and as the fallback
  when the QR window can't run.

**Why a leaked QR gets nothing.** Say an agent screenshots the QR (getting past the capture
exclusion) or someone photographs it. They hold `install_id` (public) and the challenge.
- **Off the PC, only a device paired to your the companion app can post** (review-qr LOW 7). The route
  is loopback only; the one path to it from off the PC is your the companion app pairing, through the
  companion. A stranger with a photo can't post. Another phone or a test device paired to
  your the companion app can, and is treated like any other poster below.
- **A poster with the code** (an agent on the PC, or such a device) can make keys, sign
  valid pops and post a bundle:
  - **before your phone's**, it's held, and the QR window stops showing the code and says
    "A device answered this code. Your phone should now show a fingerprint. If it doesn't,
    Cancel." (review-qr MED 1). An agent can post within milliseconds of reading the code,
    so your phone may never get to scan it. Then **nothing is detected automatically**:
    nothing burns, and what protects you is that your phone shows no fingerprint, so there's
    nothing honest to type (the agent's key's fingerprint is shown nowhere on the PC), and
    the window tells you to Cancel. If your phone did scan before the code stopped showing,
    its bundle arrives second and burns the offer, and both sides say so.
  - **after your phone's**, it burns the offer, and both sides say so. It can't replace
    your phone's bundle: a second valid bundle burns, paste is refused, and the challenge is
    forgotten when the pairing ends.
- **To enrol anything, the typed text must match the held key's fingerprint**, and you type
  your phone's. Matching it means a P-256 key whose SHA-256 starts with the same 50 bits as
  a key it has never seen (the phone's key goes phone → the companion app → companion → loopback), held
  before your phone's bundle, inside 10 minutes: about 2^50 tries, and none of them can be
  checked offline against anything on the PC.
- What's left is what paste pairing already has (§1.8): an agent that **dictates** its own
  fingerprint and you type it and click Allow; UIAccess input; this process's memory. And a
  leaker **can** deny service: burn an offer, or (scripting the webview) cancel or restart
  pairings.

**Against today's paste flow**

| | Paste (0.7.2) | QR (0.7.3) |
|---|---|---|
| Where the challenge is | the webview (any agent reads it), the clipboard and its history, the companion desktop app | native memory and a capture-excluded window; the phone and the companion app in transit |
| Where the bundle comes back | pasted into the webview (clipboard again) | the companion's loopback POST; never on screen |
| A second bundle | silently replaces the first (harmless: the typed fingerprint won't match it) | **burns the offer and says so**, when both arrive. If an agent answers first and your phone never scans, nothing burns: the window says a device answered and to Cancel if your phone shows no fingerprint |
| What enrols | typed fingerprint for `decide`; a webview Allow otherwise | typed fingerprint for **every** QR enrolment |
| New surface | none | one pre-auth route (strict, size-capped, concurrency-capped, grants nothing); one native window; the QR encoder dependency |
| New denial of service | an agent cancels or restarts pairings (webview) | the same, plus a code holder burning an offer, and a local flood slowing the route (`503`, retried; never a lockout) |
| Steps for you | copy, paste, wait, copy, paste, tick, type, click | scan, tick, type, click |
| Unchanged | the bundle, the pops, the 50-bit fingerprint, the Allow dialog's input rules, the announcement, §1.8's limits | |

**Tests (0.7.3, with mutations run per §3)**
- The route: first valid holds; after Allow a resend's `enrolled` carries the id of the
  client just created, and no other state and no `410` carries `client` (mutation: dropping
  it, or adding it to `waiting`, fails a test); a resend returns the state, including one
  with **altered but valid signatures** (`s` → `n − s`) and one **signed again** with the same keys; a
  second valid bundle (another `sign_key`, another `read_key`, another `dev`) burns and
  both callers see it; a second bundle after the first answer still burns (the challenge is
  kept); every `410` case gives byte-identical answers; a paste pairing live → `410`; agent
  credentials refused; unknown fields and over 4 KiB refused.
- Load: while another task floods the route with bundles that don't verify, the real
  bundle is still held within a few `503` retries, and nothing is ever answered `429`;
  50 failures raise the heads-up once.
- The no-auth match: the near-miss table and the Host/Origin checks (above).
- Mutations: dropping the burn (second bundle replaces), dropping the pop check, comparing
  signature bytes instead of the three values (the altered-signature resend then burns),
  forgetting the challenge at the first answer (the second bundle then gets `410`),
  answering `410` differently per case, refusing a verified bundle under load, and a prefix
  or case-insensitive no-auth match each fail a test.
- Enrolment: a QR pairing with only `read` ticked can't be confirmed without a
  `HardwareAllow` for its fingerprint (mutation: the 0.7.2 `decide`-only check fails it);
  paste and QR refuse each other's bundle; `qr: true` for *Program on this PC* is refused.
- No leaks: the challenge never appears in the webview's IPC results, the audit, the log,
  state.json, events or toasts (a canary challenge, scanned for).
- The window (hidden desktop, `ORCH_UI_TESTS=hidden`, `#[ignore]` otherwise): created
  hidden, shown only after the affinity is read back; a failed affinity never shows a code;
  a paint with the affinity cleared paints blank; `WM_PRINT` and `WM_PRINTCLIENT` paint
  blank; minimise and lock paint no code; the first bundle stops the code and shows the
  "A device answered" text; the end of the pairing closes it; `WM_GETTEXT` returns only the
  title. A QR round-trip test decodes the module grid back to the line. The capture probe
  list (above) is run once at L2.
- Replace: the old client stays live until the new one's first authenticated request, then
  both it and stale tries go in one write; a never-connecting new client leaves the old one
  working; a revoked or non-phone target is refused at Allow; a target changed after the
  dialog opened is refused at confirm (mutation: dropping the target from `HardwareAllow`
  fails it).

### 1.4 Signing rules (all strings)

From WIRE §1, §2 and §9:
- `lp(x)` is a u32 big-endian length, then the bytes.
- **Labels are a fixed set**, each ending in `\0`, with no variables inside a label (R2):
  `orch/v1 req\0`, `orch/v1 enroll-pop\0`, `orch/v1 decide\0`, `orch/v1 batch\0`,
  `orch/v1 control\0`, `orch/v1 revise\0`, `orch/v1 done\0`, `orch/v1 inbox\0`,
  `orch/v1 need\0`, `orch/v1 resolve\0`, `orch/v1 chat\0`, `orch/v1 revoke\0`; from 0.7.2b
  `orch/v1 permission\0`, `orch/v1 kill-all\0`, `orch/v1 chat-op\0`; from 0.7.3
  `orch/v1 setting\0`,
  `orch/v1 spend\0`, `orch/v1 setreq\0`; from 0.8.0 `orch/v1 pipeline-decide\0`,
  `orch/v1 pipeline-pick\0`. A test lists them and checks that none is a prefix
  of another (the `\0` ending is what keeps `chat\0` and `chat-op\0` apart).
- **Keys are domain-separated:** `read_key` signs only `req` and its own pop; `sign_key`
  signs only its pop and the intent kinds. The server picks the one key from the header
  (`Authorization` or `Orch-Intent`), never tries the other, and answers any other pairing
  with `401 bad_signature`. After the legacy routes go (§8, "Retiring the legacy routes"),
  `sign_key` is the only Orchestrator signing key on the phone.
- **Field encodings** (S13):
  - integers (`ts`, counts) are decimal ASCII, no sign, no leading zeros;
  - hashes are 64 lowercase hex characters;
  - ids and text are UTF-8 exactly as sent;
  - booleans are `0` or `1`;
  - an absent optional value is the empty string.
- **Every string starts** `label ‖ lp(install_id) ‖ lp(client id)` (N2), so a signature is
  bound to this install, this client and this domain.
- Signatures are DER ECDSA P-256 / SHA-256, in standard base64. **Low-S isn't required**,
  so nothing dedupes on, or uses as a key, signature bytes. Use nonces.
- **All MAC, tag and hash compares use `subtle::ConstantTimeEq`** (R4). There are no HMACs
  in 0.7.x, but the rule is written down for the later session channel and stream tickets.
- **One vector file**, `docs/api-vectors.json` (R13), holds every string and signature, the
  legacy `legacy-prefix` ones included, plus the `payload_hash` vectors. It's shared with
  the companion app, and a test checks every vector.

### 1.5 Request authentication (every `/api/v1` request that isn't an intent)

```
Authorization: Orch-Sig v=1,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUCIQ…
```

```
sig = ECDSA(read_key, "orch/v1 req\0" ‖ lp(install_id) ‖ lp(client) ‖ lp(METHOD) ‖ lp(target)
                      ‖ lp(sha256hex(body)) ‖ lp(ts) ‖ lp(nonce))
```

- **`target`** is the request target **exactly as sent**: path, `?`, then the query, with
  percent-encoding untouched (S13). The server checks the raw bytes it received, so there's
  nothing to canonicalise. Relays must forward the target unchanged. Thread names in paths
  are percent-encoded by the client however it likes, since the bytes are what's signed.
- **Routing decodes every segment** (0.7.2b, review-072b2 MED 1): a route's fixed words are
  compared with the percent-decoded segment, so `…/needs/{id}/%61nswer` is the `answer` row
  and never reaches a `{param}` row below it. An intent doesn't sign its target, so a relay
  that re-spells the path gets the same route. The `{action}` row also refuses `answer`.
- **The header is parsed strictly** (R8, B2):
  - it appears exactly once, with fields in exactly this order, no spaces, no repeats;
  - `client` is `c_` plus 6–16 of `[0-9A-Z]`;
  - `ts` is 1–12 digits;
  - `nonce` is 16–128 of `[A-Za-z0-9_-]`;
  - `sig` is standard base64, at most 200 characters;
  - anything else gives `401 bad_auth_header`.
- **`ts`** must satisfy `now − 120 ≤ ts ≤ now + 5` (R3), where `now` is the PC clock.
  `GET /api/v1` returns `server_time`, so clients can correct for drift.
- **Never accepted:** `X-Orch-Token`, `?t=`, an MCP session secret in any header or form,
  the browser UI's session, and any `Origin` header (no CORS, no browser clients: N3).
  `X-Forwarded-For` and similar headers are ignored (R7).
- **Bodies:** every v1 body type is `#[serde(deny_unknown_fields)]` (R8).
- **SSE:** clients that can set headers (all supported ones) sign the `GET /events` request
  itself. There are no stream tickets in 0.7.x.

### 1.6 Intents: phone-signed actions (0.7.2)

On an intent route **the intent signature is the request's authentication** (B4). There's
no `Authorization` header, and so one nonce, not two.

```
Orch-Intent: v=1,kind=decide,client=c_7Q2M9K,ts=1795887000,nonce=…,sig=…
```

The server rebuilds the string from the JSON body's typed fields and the **current** state,
then verifies it with the client's `sign_key`. Each route has one fixed field list. The
phone builds the same string from fields it showed the user, never from a string the server
sent (pitfall 6):

| `kind` | Signed after `label ‖ lp(install_id) ‖ lp(client)`, then `lp(ws)` (except `revoke`) |
|---|---|
| `decide` | `lp(item_id) lp(decision) lp(revision) lp(payload_hash) lp(sha256hex(reason))` |
| `batch` | `lp(count)`, then for each item in order: `lp(item_id) lp(decision) lp(payload_hash) lp(sha256hex(reason))` |
| `control` | `lp(action ∈ pause, unpause, kill_on) lp(target ∈ outbound, workspace)` (S2: there's no `kill_off`; resuming is always per workspace through `unpause`). On `PUT /kill-switch` (`kill_on`, target `outbound`) the `ws` is `*` for `scope: "all"` (which needs `stop` on `"*"`) and `""` for the default `scope: "workspaces"` (the client's granted business workspaces): both have vectors |
| `revise` | `lp(item_id) lp(base payload_hash) lp(sha256hex(new payload))` |
| `done` | `lp(item_id) lp(files_hash)` |
| `inbox` | `lp(name) lp(sha256hex(data))` |
| `need` | `lp(entry_id) lp(entry_kind) lp(sha256hex(entry text)) lp(action) lp(sha256hex(canonical params))`. The entry text is the raw bytes of title, tldr and why, joined by `\n`, which the phone recomputes from what it shows (S1). Params are fixed per action: `until` and `step` as decimal, `text` as UTF-8, and `answer` as the answers JSON exactly as sent (S4). |
| `resolve` | `lp(thread) lp(resolved) lp(sha256hex(note))` |
| `chat` | `lp(thread) lp(turn_id) lp(sha256hex(text)) lp(sha256hex(attachment hashes joined by "\n")) lp(queue)` (the queue flag, `0`/`1`) |
| `pipeline_decide` | `lp(pid) lp(item) lp(stage) lp(verdict ∈ approve, redo) lp(etag) lp(sha256hex(note))` (0.8.0; `pid`, `item`, `stage` from the path; §3.10) |
| `pipeline_pick` | `lp(pid) lp(item) lp(stage) lp(choice) lp(etag)` (0.8.0; §3.10) |
| `revoke` | nothing more, and **no `lp(ws)`**: it revokes the signing client itself (N5) |
| later kinds | `permission`, `kill_all`, `chat_op` (0.7.2b) and `setting`, `spend`, `setreq` (0.7.3): field lists in §8 |

All end with `lp(ts) lp(nonce)`.

**Rules:**
- **The kind must match the route.** Each intent route accepts exactly one `kind`, and any other gives `401 bad_signature`, so a signature for one verb can't be used on another route There are two listed exceptions, and in both **the server picks the kind, never the header**: `PUT /kill-switch` picks it by body (`on:true` takes `control`, `on:false` `kill_all`: §3.6, 0.7.2b), and `POST …/needs/{id}/answer` picks it by the **stored entry** (an alert entry takes `need`, any other entry `chat_op` with op `need_answer`; 0.7.2b). A header kind that isn't the one picked gives `401 bad_signature` and nothing happens. The server also rebuilds the string under the **route's** (or the picked) kind, never the header's.
- **The phone's view travels in the body** (0.7.2b, as relayed by the orchestrator 2026-11-29): every hash or epoch the phone signed over what it saw is also sent in the body (`payload_hash`, `files_hash`, `entry_hash`, and from 0.7.2b `input_hash`, `resumes_hash` and `subject`). The server verifies the signature over the body's value, then compares it with the current state; a mismatch is `409 stale_view` (or `epoch_changed` for an epoch). Nothing runs, the nonce isn't used up, and it doesn't count toward `suspect`. A body value the signature doesn't cover is `401 bad_signature`.
- **The current hash only.** The `payload_hash` and `files_hash` in the string must equal
  the item's current values, or the reply is `409 stale_view` and nothing happens. The
  approval records the signed hash, so an item changed later is void (the existing rule).
- **The phone recomputes `payload_hash`** from the fields it displays, using the existing
  recipe and vectors, and refuses to sign on a mismatch. This is what makes a fake server
  harmless (B2): a server that shows reworded fields but relays the real hash is caught on
  the phone.
- **Revisions** (S6): approving a revision signs the **revision's** `payload_hash`. Only a
  revision created by the same client or the window can be approved through v1, so a draft
  planted by another client can't ride along. `revise` itself is an intent, so it's gated
  by the decisions switch.
- **Grants are used once, within 120 s** (R3): `now − 120 ≤ ts ≤ now + 5`. Each nonce is
  recorded as used **before** the action runs, and `ts` must be ≥ the app's start second
  + 1. There's no confirm step, so there's no gap between signing and running (confirms are
  cut, §8 Later-B).
- **Face ID covers reject as well as approve** (design 13 §6.3).
- `force` (approving an item that failed its capacity check) stays **window-only**, as in
  the legacy route.
- **`hash_v` 1 items aren't signable over v1** (`409 old_hash_version`: decide them in the
  window or through the legacy route). Version 1 doesn't cover `summary`, `risk`, `urgent`
  or `tldr`, so a server could reword those undetected. For `hash_v` 2 items the phone
  shows no `tldr`, only the fields that version covers.

**Check order** (after WIRE §4.2 and today's `decide`; as built in 0.7.2):
1. header format;
2. the kind is this route's (it depends on the header only);
3. client known, verified (it has its `CLIENT_ENROLLED` line) and with a `sign_key`
   (steps 1–3 run before the body is read, which is capped per route);
4. *(0.7.2b: moved after the signature, step 8)*;
5. *(0.7.2b: moved after the signature, step 8)*;
6. grant for this workspace and scope;
7. the decisions switch;
8. signature; then, for the key's holder only: not revoked, a `sign_key` paired through
   the native Allow (C3), the ts window, start + 1 s;
9. nonce unseen, or a retry of the same intent, which gets its stored reply (only ever
   for a valid signature);
10. rate limit (valid intents only, so bad signatures made with a phone's id can't use
    up its allowance: S1);
11. current hashes;
12. the route's own checks.

The nonce is used up only when step 11 passes. Nothing runs before step 11.
- A chat intent's attachment hashes are of the files' bytes as read when the request is
  checked. An agent can still change a file after that (§1.8).

### 1.7 Replay, rate limits and lockout

- **The nonce cache** is **per key** (N2): one for each client's `read_key` and one for its
  `sign_key`. Each has a 15-minute TTL (well above twice the 120 s window) and at most
  4,096 entries. **When it's full, new requests are refused with 429; live nonces are never
  evicted** (R5). Because the cache is in memory, the start + 1 s rule covers restarts.
  - **GETs don't use up a nonce.** They're checked against the cache but never stored,
    because replaying a read changes nothing. Polling can't fill the cache.
  - **Stop routes never get "cache full".** A replayed stop only stops again, so when the
    cache is full a stop runs without storing its nonce.
  - **Intents never get "cache full".** They have their own `sign_key` cache, and the
    30-per-minute intent limit caps it at 450 live entries.
- **Idempotency** (S12): a retry with the same nonce and the same body hash **within the
  120 s window** gets the stored first reply. After that, the ts check refuses it. The
  legacy routes keep their own nonce store and keep answering `replayed_nonce`. The keys
  differ (R2), so the APIs can't replay into each other.
  - **Only a successful write's reply is stored.** A write that failed (4xx/5xx) used up
    its nonce but stored nothing, so a retry with the same nonce gets `409 replayed_nonce`:
    retry with a new nonce (and the same `turn_id`, so a send isn't doubled).
- **Rate limits** are per client: reads 20/s (burst 60), writes 2/s, intents 30/min. The
  `stop` routes are never limited below 1/s. A 429 carries `Retry-After` (C7). There are no
  `RateLimit-*` headers.
- **No lockout** (S1, R7, front R1):
  - 10 bad signatures in 5 minutes marks the client `suspect`, which raises one Needs you
    heads-up an hour ("Stream Deck: 10 bad signatures").
  - A suspect client's **valid** requests still pass, so an agent spamming bad signatures
    with the companion app's id can't lock the companion app out.
  - There are no per-IP limits: every request comes from 127.0.0.1 (loopback, and the companion app
    desktop).
  - Unknown client ids share one small global bucket, so a probe can't flood the audit log.
    From 0.7.2b every refusal before or at the signature (`bad_signature`) and every
    request from a revoked client draws from it, so its `Retry-After` is the same for all
    of them and a revoked id is no way around it.

### 1.8 Limits that remain

- **An agent can use any on-PC key**, so it can do anything a PC client's grants allow:
  read, stop, act, and chat as "via <client>". That's the deliberate ceiling. Nothing
  approves, resumes or hides an alert without the phone.
- **The guarantee behind phone decisions is one thing** (X1, review-072a, -rr1, -072d):
  the native Allow dialog (§1.3 step 5) enrols a `decide` client only when **you type, with
  real keys, the fingerprint your phone shows**, it matches the bundle's, **and you click
  Allow with a real mouse or touchpad**. It holds
  against an agent that can script the webview, send or post window messages and use
  ordinary SendInput. It does **not** hold against one that can run native code against
  your session in either of these two ways:
  - **UIAccess input.** Windows reports input injected by a process with the UIAccess
    attribute as `IMO_HARDWARE`, and public research reports a same-user route to a
    UIAccess token. Such a process can type into the dialog.
  - **Orchestrator's own process memory** (same user: it can be debugged or written to).
    That's beyond any dialog; it's the same ceiling as editing state.json.

  An agent that pastes its own software `sign_key` can open the dialog (it can drive the
  window) at a moment it chooses, move or enable its windows and move focus (a posted Tab
  still does), but it can't type into it, can't press Allow, and your phone shows a
  different fingerprint from its key's. Opening it while you type something it dictated
  gets it nothing on its own: focus starts on Cancel, keys type nothing for the first second
  after the dialog is activated or the entry focused, Enter doesn't submit, and only your
  click on Allow does (§1.3 step 5). What's left:
  - **You typing a code an agent dictated and then really clicking Allow.** Neither the
    pairing view nor the dialog shows a phone's fingerprint, but an agent can show any text
    on the screen or in chat and ask you to type it. Type only what your phone shows; the
    dialog says so. A window from another process over the dialog counts as moving it
    (§1.3 step 5), so the agent can't show its prompt *over* the dialog while you type into
    it and click Allow, but it can show one *next to* the dialog, or before it opens.
  - **The dialog's pixels.** Any same-user process can draw on another window's pixels
    (`GetDC`), and no window check sees that: an agent can paint its own text over the
    dialog's warning until the dialog next repaints. Changing the title, warning or status
    line with `WM_SETTEXT`, hiding them, or covering the dialog with a window are caught
    (§1.3 step 5); painting isn't. So the guarantee rests on the phone's fingerprint, your
    real keys and your real click, not on what the dialog shows.
  - **A cover shown only between checks.** The cover check runs every 100 ms and on each
    key and click. A window shown and hidden again entirely between two checks isn't seen;
    it would be on screen under 100 ms at a time, and it has to be gone at every key and at
    both halves of the click.
  - **Hardware the agent controls** (a HID device), as before.
  - The UIAccess and process-memory routes above. The red team is asked to try the
    UIAccess route (§8, 0.7.2 red team).

  An enrolment you didn't make is also announced on the never-muted channel.
- **An agent can drive the window** with synthetic input. Apart from typing in the Allow
  dialog, the window's buttons are as exposed as they are today.
- **An agent can change a file after you sign a message that attaches it.** A chat
  intent signs the attachments' bytes as read when the request is checked; the agent
  reads the file later, from a folder any same-user program can write. A copy kept out of
  agents' reach isn't possible on this PC, so treat attachments as the agent's view, not
  as signed content.
- **An agent can edit state.json while the app is closed**, for example to add a client. At
  startup the app flags, and refuses, any client without a matching `CLIENT_ENROLLED` audit
  line. Since Edit access, it is the client's last `CLIENT_ENROLLED` or `CLIENT_GRANTS`
  record that must bind its current grants (§1.3 step 8). That raises the bar but doesn't
  close it (the same known limit as phones).
- **An agent can rewrite instance.json** to point the companion app desktop at a fake server. The fake
  server can't get a usable signature for anything the phone didn't recompute (§1.6), so
  the worst case is a wrong *read* view (and with it, a denial of service). A host key that
  signs responses arrives with Later-A.
- **The companion app desktop sees plaintext** in the gateway model (§5.1). It's the user's own
  assistant and holds no authority: every decision is the phone's signature, checked by
  Orchestrator.

## 2. Errors and pagination

Errors keep today's shape, with fields added:

```json
{"error": "stale_view", "message": "The item changed since you looked: reload and sign again.",
 "status": 409, "request_id": "r_01J…"}
```

| Status | `error` |
|---|---|
| 400 | `bad_request`, `reason_required`, `bad_cursor` |
| 401 | `client_auth_required`, `bad_auth_header`, `revoked_client`, `stale_ts`, `bad_signature`, `intent_required`. From 0.7.2b `unknown_client` is no longer sent: an unknown id, an unverified client, a client without a `sign_key` (intents) and any signature that doesn't verify (live or revoked client) all get `bad_signature` with one fixed message, and `revoked_client` and `stale_ts` come only after a valid signature (0.7.2b "Probing client ids") |
| 403 | `missing_scope` (names the scope and workspace), `window_only`, `decisions_off`, `origin_refused`; 0.7.3 `settings_off`, `spend_off` |
| 404 | `no_workspace` (also for workspaces outside the client's grants), `no_thread`, `no_item`, `no_need`, `no_attachment`, `no_revision`; 0.7.2b `no_media` |
| 409 | `replayed_nonce`, `stale_view`, `not_pending`, `already_answered`, `capacity_failed`, `use_queue_route`, `foreign_revision`, `decide_failed`, `workspace_paused`, `epoch_changed`, `old_hash_version`, `conflict`, `not_latest`; 0.7.2b `too_long_for_phone`, `use_questions_route` |
| 412 | `rev_mismatch` (`If-Match` on an unsigned write) |
| 413 | 0.7.2b `too_large` (media over 200 MB, upload over 25 MB) |
| 415 | `no_thumbnail` |
| 416 | 0.7.2b `bad_range` (media and attachments `full`: not one `bytes=` range inside the file; `Content-Range: bytes */<size>`) |
| 429 | `rate_limited`, `nonce_cache_full` |
| 500 | 0.7.2b `response_too_large` (a body over `RESPONSE_CAP`, 768 KiB, is never sent cut short) |
| 503 | `starting_up` |

**Pagination:** lists take `?limit=` (default 50, max 200) and `&cursor=`, and return
`{"data": [...], "next_cursor": "…" | null}`. Messages page by id instead (§4).

## 3. Routes

Base: `http://127.0.0.1:<port>/api/v1`. The port comes from instance.json (it isn't a
secret). Every route names its workspace. v1 never uses or changes the window's current
workspace, which means refactoring the IPC read paths to take `ws` (0.7.0).

**Auth column:** `req` = request auth (§1.5); `intent:<kind>` = phone intent (§1.6).

### 3.1 Meta and clients (0.7.1)

| Route | Scope | Auth |
|---|---|---|
| `GET /` | any | req (returns version, `server_time`, the caller's grants) |
| `GET /me` | any | req |
| `DELETE /clients/me` | any | req for a client with no `sign_key`; **an intent (`kind=revoke`) or the window** for a client with one (N5), so an agent holding the on-PC `read_key` can't silently revoke the phone's decision key |

Listing other clients, and narrowing them, happen in the window (C6).

### 3.2 Workspaces, status and snapshots (0.7.1)

| Route | Scope | Auth | Source |
|---|---|---|---|
| `GET /workspaces` | status | req | the workspaces in the grants |
| `GET /workspaces/{ws}/status` | status | req | counts, paused, busy, Needs you count, urgent count, minutes, usage % |
| `GET /workspaces/{ws}/snapshot` | read | req | the business snapshot (same body as the feed), `rev`, ETag, 304 |
| `GET /workspaces/{ws}/state` | read | req | threads, queue summary, Needs you, pauses and lines in one body, with `rev` (any workspace kind) |
| `GET /search?q=&ws=` | read | req | always filtered to the granted workspaces, even with no `ws` (N4) |

**Fixed in 0.7.2b (a 0.7.1 bug, found 2026-11-29):** `GET …/state` took its `needs` from
the window's state push, which lists the Needs you of the workspace the **window** shows. A
client granted only workspace B, asking for B's state while the window showed A, got A's
entries. It now serves `needs_json` of `{ws}`. Test
`state_serves_its_own_workspaces_needs_not_the_windows`; mutation W1 (the old line).

### 3.3 Threads and chat

| Route | Scope | Auth | Release | IPC |
|---|---|---|---|---|
| `GET /workspaces/{ws}/threads` · `GET …/threads/{t}` | read | req | 0.7.1 | |
| `GET …/threads/{t}/messages?after=<mid>&before=<mid>&limit=` | read | req | 0.7.1 | §4 |
| `POST …/threads/{t}/messages` `{text, turn_id, attachments?, queue?}` (at most 10 attachments, each a file the app recorded for this workspace: media sent there or a file attached there) | chat | req (via client) / intent:chat ("you") | 0.7.1 / 0.7.2 | `send` |
| `PATCH …/threads/{t}/messages/{mid}` `{text}` | chat | req; only the client's own messages, and only while no one else (the user, another client) wrote after it (`409 not_latest`: the branch would wipe their turns). It stops the running turn only if that turn is the client's own. An edit that waits in the queue is checked again just before it runs, and dropped (with a notice in the chat) if someone else wrote after the message meanwhile | 0.7.1 | `edit` |
| `POST /workspaces/{ws}/threads` `{name, task?}` | chat | req; a taken name gives a plain `409 conflict` that doesn't say whether it's taken in another workspace | 0.7.1 | `thread_create` (default model and backend only) |
| `POST …/threads/{t}/stop` | stop | req | 0.7.1 | `/api/stop` |
| `POST …/threads/{t}/resolve` | decide | intent:resolve | 0.7.2 | `resolve` |
| `GET …/threads/{t}/queued` · `POST …/queued/{id}/now` · `DELETE …/queued/{id}` · `DELETE …/queued` | read / chat | req; `now` and `DELETE` act **only on the client's own queued messages**, and `DELETE …/queued` clears only those (N1) | 0.7.1 | `queue_msg` |
| `GET /workspaces/{ws}/questions` · `POST …/questions/{id}/answer` | read / chat | req; **tool-permission and effort prompts** (Allow, Always allow, Deny) are left out and answer `403 window_only` (from 0.7.2b, permission prompts are listed and answered by `intent:permission`, §8). The agent reads a client's answer as `A (via <name>, not the user): …` | 0.7.1 | `answer` (recorded "via client") |

The `orchestrator` alias for `{t}` addresses the workspace's orchestrator.

**Held messages stay held** (N1): `now` on a message waiting in a paused business workspace
returns `409 workspace_paused` and leaves it queued. Only a "you" message (a phone intent)
runs while paused.

### 3.4 Needs you

| Route | Scope | Auth | Release | IPC |
|---|---|---|---|---|
| `GET /needs` · `GET /workspaces/{ws}/needs` | read | req | 0.7.1 | `needs_json` |
| `POST …/needs/{id}/{pin, unpin, step, snooze, unsnooze, done, dismiss}` on a non-alert entry | act | req | 0.7.1 | `need` |
| the same on an **alert** entry (S6) | decide | intent:need | 0.7.2 | `need` |
| `POST …/needs/{id}/answer` on a non-alert entry | chat | req | 0.7.1 | `need` answer |
| `POST …/needs/{id}/answer` on an **alert** entry (S4) | decide | intent:need (`action=answer`) | 0.7.2 | `need` answer |

Entries of kind `decision` and `manual` answer `409 use_queue_route`. Permission prompts,
agents' cross-workspace messages and setting requests answer `403 window_only`. A `stuck
{text}` is stored, but **its text is never pushed**: the push says only "a step is stuck"
(R11). A client's action closes the entry `by: "client"`, and the agent is told "a paired
API client (<name>)" did it, with any note labelled "(via <name>)", never as the user's.

### 3.5 Queue and decisions

| Route | Scope | Auth | Release | IPC |
|---|---|---|---|---|
| `GET /workspaces/{ws}/queue?status=&cursor=` · `GET …/queue/{item}` (ETag = payload_hash) | read | req | 0.7.1 | |
| `GET …/queue/{item}/attachments/{name}?size=thumb\|full` | read | req | 0.7.1 | `feed_attachment` |
| `POST …/queue/{item}/files` | act | req | 0.7.1 | manual file (adds only) |
| `POST …/queue/{item}/decision` `{decision, reason?, revision?, payload_hash}` | decide | intent:decide | 0.7.2 | `queue_decide` |
| `POST …/queue/decisions` `{items:[{item_id, decision, payload_hash, reason?}]}` (at most 50; batch, all-or-nothing validation; covers the companion app's `decide_batch` and approve-low-risk) | decide | intent:batch | 0.7.2 | `queue_decide` × n |
| `POST …/queue/{item}/revisions` `{base_hash, payload}` | decide | intent:revise | 0.7.2 | `revise` |
| `POST …/queue/{item}/done` `{files_hash}` | decide | intent:done | 0.7.2 | `queue_done` |
| `POST /workspaces/{ws}/inbox` `{name, data}` (≤ 25 MB, at most 100 MB per client per day) | decide | intent:inbox | 0.7.2 | `inbox_drop`. It's an intent **for parity with the companion app**, which signs inbox, not for safety: a dropped file approves nothing. |

The decision path is **the same function** the window and the legacy phone route use. The
audit line is `APPROVED q10 by=user via=client:<fp>`, `item_decided` carries `via`, the
kill switch still holds execution, and anything changed after approval is void.

### 3.6 Pauses, kill switch, phone switches

| Route | Scope | Auth | Release | Result |
|---|---|---|---|---|
| `GET /workspaces/{ws}/pauses` | status | req | 0.7.1 | `{outbound, workspace, by, via, rev}` |
| `PUT …/pauses/{target}` `{paused:true}` | stop | req | 0.7.1 | `by: "client", via: "client:<fp>"` (S7); the 0.6.8 push rate limit applies |
| the same, phone-signed | stop | intent:control | 0.7.2 | `by: "user"` |
| `PUT …/pauses/{target}` `{paused:false}` | decide | intent:control (`unpause`) | 0.7.2 | `by: "user"`; **this is also how the kill switch goes off**, one workspace at a time (S2) |
| `PUT /kill-switch` `{on:true}` | stop | req, or intent:control (`kill_on`, 0.7.2: `by: "user"`) | 0.7.1 | **only the client's granted business workspaces** (S8); `scope: "all"` only for a `"*"` grant. `scope: "all"` sets `outbound_paused_all` (the app-wide switch, which covers workspaces added later); so it isn't undone by one workspace's `unpause`. **0.7.2b** clears it with `PUT /kill-switch {on:false}` and `intent:kill_all`. This route takes two kinds, and **the body picks which**: `on:true` only `control`, `on:false` only `kill_all`; any other pairing is `401 bad_signature` (§8) |
| `PUT /workspaces/{ws}/phone` `{feed:false}` / `{decide:false}` | stop | req | 0.7.1 | turning either on gives `403 window_only` |

### 3.7 Read-only views (0.7.1)

| Route | Scope | Source |
|---|---|---|
| `GET /usage` | status (percentages only) / read (everything) | plan usage, gates, efficiency, timing |
| `POST /usage/refresh` | act for `"*"` | `/api/plan-usage/refresh`. It runs a small plan turn for the whole app, so it needs `act` for every workspace |
| `GET /workspaces/{ws}/money` · `GET …/lines` · `GET …/budget` · `GET …/schedules` | read | |
| `GET /workspaces/{ws}/notes` · `GET /lessons` | read | |
| `GET /settings` | read (`"*"` only) | secrets and api_key as presence only; `usage` is app-wide, and the window's workspace's fields (`permission`) are left out |
| `GET /busy` · `GET /workspaces/{ws}/digests` | status | |
| `POST /workspaces/{ws}/digests/send-now` | act | that workspace's digest (never the window's); at most once a minute per workspace (429) |
| `POST /workspaces/{ws}/notifications/test` | act | `notify_test`, with **fixed** text (R11); at most once a minute per workspace (429) |
| `POST /app/show` | act in any workspace | bring the window to the front; at most once a minute (429) |

### 3.8 Coverage: every window op has a home

A unit test keeps a committed table, `IPC_COVERAGE`, of every op in `USER_OPS` and the
`handle_ipc` match, each with a route or a window-only status. A new op fails the build
until it's classified (N9: `now`, `remove` and `clear` are sub-ops of `queue_msg`).

| IPC op | v1 |
|---|---|
| `send` `edit` `answer` `queue_msg` `thread_create` (plain) | chat, 0.7.1 (`send`: "you" via intent, 0.7.2) |
| `resolve` | intent:resolve, 0.7.2 (N9, B1) |
| `queue_decide` `queue_approve_low_risk` `queue_done` | intents, 0.7.2 |
| `need` | act 0.7.1 / intent:need 0.7.2 |
| `set_outbound_paused` `set_workspace_paused` | on: stop 0.7.1; off: intent 0.7.2 |
| `set_phone_feed` `set_phone_decide` | off: stop 0.7.1; on: **window only** |
| `pipeline_decide` `pipeline_pick` | intent:pipeline_decide / intent:pipeline_pick, 0.8.0 (§3.10; `user` gates only) |
| `pipeline_gate` | **window only, always** (check stages and gate changes stay in the window) |
| `pipeline_archive` | **window only for now** |
| `notify_test` `digest_now` | act 0.7.1 |
| `permission` `settings_user` `mix` `configure` `line` `set_notify` `busy_set` `set_digests` `set_lesson_scope` `set_workspace_kind` `set_capacity` `set_budget` `schedule` `xws` `notes_user` `lessons_user` | **window only until 0.7.3**, which moves the `SETTINGS_V1` ops to Face ID intents; `permission`, `xws` and `set_workspace_kind` stay window-only (§8) |
| `vault_set` `vault_remove` `orch_reset` `thread_delete` `import` `workspace_close` `update_install` | **window only for now** (admin; C6) |
| `phone_enroll_*` `client_enroll_*` `phone_revoke` `copy` `inbox_clipboard` `pop_out_pane` | **window only, always** |

Busy mode stays window-only. It hides alerts, so it would need `settings` plus a signature,
and the Stream Deck busy button is dropped (S10).

### 3.9 Events (live only)

- `GET /api/v1/events?ws=a,b&types=…` (SSE). It's signed like any GET.
- Event names reuse the feed's snake_case names exactly (`item_created`, `item_decided`,
  `pause_changed`, `kill_switch`, `payment`, `needs_you`, `busy_changed`, `digest`, …),
  plus:
  - `message_created {thread, mid, turn_id, origin, tainted}` (`tainted` is a boolean
    here and on stored messages; every other object carries a list of field names)
  - `message_edited {thread, mid, rev}`
  - `turn_delta {thread, turn_id, n, text}` (`n` counts from 1 per turn)
  - `turn_ended {thread, turn_id}`
  - `queue_item_voided`, `client_enrolled {name, fp}`, `client_revoked`; `thread_changed`
    is reserved and **never sent** (as built: no code path emits it, API samples 26ba58d)
- **Needs you** events come from **every workspace kind**, not only business ones:
  - `needs_you_changed {ws, count, urgent, minutes}` after any change to the workspace's
    list (`count` open entries, `urgent` of them urgent, `minutes` their estimate).
  - `needs_you {ws, ref, entry_kind, priority, text, push: "needs_you", level_hint}` once
    per new open entry, any priority. `priority` is `urgent|today|week|whenever`;
    `level_hint` follows it (`urgent`, `important`, `normal`, `info`). Each entry is sent
    once per `ref`: not again on later changes, after a snooze or after a restart. An entry
    that is reopened, or a queue item that becomes a manual step (its `ref` changes from
    `queue:X` to `manual:X`), is announced again as a new entry. The app remembers at most
    the last 3,000 sent entries, and forgets those of workspaces it no longer knows. Entries
    made before the app first ran with this behaviour are never sent (no flood after an
    upgrade); read them from the snapshot.
  - The Command chat (the app's top-level orchestrator, which has its own home folder) is a workspace key
    like any other here: its own Needs-you items also send `needs_you` and `needs_you_changed` to v1
    clients that can read every workspace (`"*"` read), and to clients with read on that key.
  - The app's own phone push (ntfy/Telegram) is unchanged: business workspaces, urgent
    entries only. The legacy business feed (`/api/business/{ws}/events`) stays
    business-only (a feed whose workspace leaves business mode or turns its feed off ends
    at its next event), but it carries the same `needs_you` lines as the stream, now for
    every priority and every pending queue item, not urgent only, so a client that acts
    on `push` or `level_hint` will act more often. Like every business event, the lines
    also carry `kind`, `event` and `ts`.
- **`id:`** is a per-connection counter, for deduping only. There's **no replay** (R1, C1):
  after a reconnect the client resumes as in §4.
- **Limits:** at most 4 open streams per client and 32 in all (`429 too_many_streams`), and
  a stream lasts at most 24 h. A stream rechecks its client on every event and at least
  every 15 s; once the client is revoked or unverified it sends `client_revoked` and
  closes.
- Events of a thread the app doesn't know are dropped. A workspace's orchestrator is named
  `orchestrator` in `thread` (the route alias), as in `turn_delta`, `message_created` and
  `turn_ended`.
- **Visibility** (S9):
  - A client gets events only for workspaces where it holds `read`. With only `status`, it
    gets the counter events (`needs_you`, `needs_you_changed`, `pause_changed`,
    `kill_switch`, `busy_changed`) with their `text` fields **removed**. `kill_switch` keeps only
    `paused`, `by`, `via` and `scope`.
  - **Events with no workspace** (`settings_changed`, `usage_changed`, xws events, client
    events) go only to clients with a `"*"` read grant. The exception is
    `client_enrolled {name, fp}`, which goes to every client (§1.3).
- **Redaction on read** (S9): text is passed through `vault::redact` **when it's sent**, not
  only when it's stored, so a secret added to the vault later is still redacted.
- **Tainted text and control characters** (R12):
  - Any field written by an agent or a buyer is listed in `"tainted": […]`.
  - Clients and the window render control characters visibly (`\n` as ⏎, other C0/C1 as
    `\u{…}`). A summary can't hide a second line.
  - All hashes are over the **raw** bytes.

### 3.10 Pipelines: board reads and signed stage decisions (0.8.0)

Generic: "a paired phone companion app". All routes under `/api/v1`; reads signed as §1.5, intents as
§1.6. Every body type `deny_unknown_fields`. All strings below are UTF-8 exactly as sent in the JSON
(decoded), hashed raw.

**Reads** (request auth, scope `read` on `{ws}`; status-only clients get `403`):

| Route | Returns |
|---|---|
| `GET /workspaces/{ws}/pipelines` | `{pipelines: [{id, title, items, waiting, problems, rev}]}`; a file with errors: only `id` and `problems` (a count) |
| `GET /workspaces/{ws}/pipelines/{pid}` (ETag = `rev`) | `{id, title, stages:[{id, label, gate, needs}], items:[{id, title, cells:{<stage>: CELL}}], extras:{eta, status, trail}, rev, tainted:[…]}` |
| `GET …/pipelines/{pid}/items/{item}/stages/{stage}/files/{slot}?size=thumb\|full` | the file; `slot` = `o<n>` (output n, 0-based), `c<choice id>` (that choice's one file) or `e` (check evidence); `Range` as §3.5 attachments |

`CELL` = `{status, kind, state, files:[FILE], choices:[{id, label, file: FILE|null}], check:{result_word, evidence: FILE|null}|null, blocked_by, decided:{verdict, at_ms, source, pick}|null, approvable, view_fp, etag}`;
`FILE` = `{slot, name, sha256|"", code}`.
- `name` is the file's **last path component**, passed through the scrubber (`v1_scrub`) and listed
  in `tainted`; no directory, `root`, `output_dir`, absolute or PC path, ever. `code` is the app's
  own word: `ok`, `unavailable` (missing, or not a plain file in the workspace: link, junction,
  folder, second hard link; `open_plain` returns `None` for all of these, so they share one code),
  `too_big`, `unreadable`; no agent text, no `problem` sentences. `approvable` =
  every output and choice file `ok`. `result_word` ∈ `pass|fail|warn|other|none` (`other`: any other
  agent text, never sent).
- Agent text (`title`, `label`, choice `label`, item `title`, trail `agent`) is scrubbed **when the
  view is built** (the same `v1_scrub` the reply goes through, so the final scrub is a no-op; if it
  ever isn't, the phone's `view_fp` won't match and it refuses to sign: fail closed) and listed in
  `tainted`. Decision notes are never sent. Previous takes and role→thread names are not in v1 (Q5).
- `source` = `window` or `client:<fp>` (the v1 intent's `via`); the board shows the client's name.
- `at_ms` = `floor(Decision.at × 1000)` as an integer, `null` when undecided.
- `rev` = 16 hex of SHA-256 over the redacted body (`tagged`), `If-None-Match` → 304.
- **Event** `pipeline_changed {ws, id}`: `ws` is the v1 workspace id, mapped from the hub's workspace
  **path** (no id found: not sent); only to clients with `read` on that id.

**`view_fp`** (new; replaces the window fingerprint on the phone, which hashes full paths and raw
agent text the phone never gets): SHA-256 hex over
`"orch/v1 pipeline-view\0" ‖ lp(n_files) ‖ for each file in `files` order: lp(slot) lp(name) lp(sha256) lp(code)`
`‖ lp(n_choices) ‖ for each choice: lp(id) lp(label) lp(file? slot : "") lp(file? name : "") lp(file? sha256 : "") lp(file? code : "")`
`‖ lp(check? result_word : "") ‖ lp(evidence? slot : "") lp(evidence? name : "") lp(evidence? sha256 : "") lp(evidence? code : "")`,
with `lp` the §1.4 u32-BE length prefix, every value the exact string sent, and the counts
`n_files`/`n_choices` as §1.4 integers (decimal ASCII, no sign, no leading zeros, as `batch_parts`'
count), each inside its own `lp`. It covers every byte
of every file through `sha256`. The phone recomputes it from the fields it shows and, for every file it
loaded in full, checks `sha256` over the bytes; on any mismatch it refuses to sign (Q4).

**`etag`** (per reviewable cell): SHA-256 hex over
`"orch/v1 pipeline-cell\0" ‖ lp(pid) ‖ lp(item) ‖ lp(stage) ‖ lp(status) ‖ lp(kind) ‖ lp(state) ‖
lp(view_fp) ‖ lp(decided? verdict : "") ‖ lp(decided? decimal at_ms : "")`. The phone recomputes it.
It changes when a file's bytes, name or state code change, when the stage's status (review ↔ done)
or kind changes, or when anyone decides the cell (verdict or time). (Gate is not in it: anything but
`user` is refused outright.)

**Intents** (all of: `decide` on `{ws}`; Phone decisions on **and** turned on under 0.8.0+;
`chat` on `{ws}` for Redo; all before the signature, §1.6 steps 6–7):

| Route | `kind` | Body | Signed after `label ‖ lp(install_id) ‖ lp(client) ‖ lp(ws)` |
|---|---|---|---|
| `POST /workspaces/{ws}/pipelines/{pid}/items/{item}/stages/{stage}/decision` | `pipeline_decide` | `{verdict: "approve"\|"redo", etag, note?}` | `lp(pid) lp(item) lp(stage) lp(verdict) lp(etag) lp(sha256hex(note))` |
| `POST …/stages/{stage}/pick` | `pipeline_pick` | `{choice, etag}` | `lp(pid) lp(item) lp(stage) lp(choice) lp(etag)` |

- Labels `orch/v1 pipeline-decide\0`, `orch/v1 pipeline-pick\0`; both end `lp(ts) lp(nonce)`.
  `pid`, `item`, `stage` come from the **path** (the body carries no ids). `note` is hashed exactly as
  sent (raw JSON string value, before any trim; absent = `""`); the server trims it only after the
  signature checks, for use.
- Answers: `200 {state, etag}` (the new etag); `400 bad_request` (verdict, empty Redo note, note >
  2,000 chars); `403 missing_scope` (no `decide`; no `chat` on Redo); `403 decisions_off` (switch off);
  `403 decisions_reenable` (on from before 0.8.0); `403 window_only` (kind `check`, gate `auto`);
  `404` (no such pipeline/item/stage/choice, same bytes for each); `409 stale_view` (etag);
  `409 not_waiting` (status not review/done); `409 has_choices` / `409 no_choices`;
  `422 cant_approve` (approve/pick with `approvable` false; Redo still allowed).
- Replays: nonce once per `sign_key`, 120 s, start + 1 s (§1.7). A `409`/`403`/`422` uses no nonce
  (all are decided before it) and stores no reply; a retry of a `200` with the same nonce and body gets
  the stored reply.
- Face ID for approve, redo and pick alike. A phone decision is **the user's**: the Needs-you entry
  closes `by: "user"`, `Decision.source = "client:<fp>"`, the redo note reaches the role's thread as
  the user's words, prefixed "Redo p/i/s (from <client name>): ".

## 4. Reconnect and resume (copied from the companion app, connection design §4)

There's no event log and no global sequence (R1, C1). Message history is already stored,
so nothing new needs to persist.

- **State:** snapshots with `rev` and an ETag, never deltas. On reconnect the client sends
  `If-None-Match: "<rev>"` for each snapshot it shows. Unchanged state answers 304.
- **Messages:** each thread's messages get a stable integer **`mid`**, assigned when stored
  and increasing within the thread. Existing messages are numbered in order on first load.
  On reconnect the client asks each open thread for `messages?after=<last mid>`. That
  replaces the float `ts` id, which doesn't round-trip reliably through JSON (R1).
- **`thread_epoch`** (N3): deleting then recreating a thread restarts its `mid`s. So every
  thread has a `thread_epoch` (8 hex characters, new each time its transcript is made
  again). *Build note (0.7.1):* `orch_reset` doesn't clear the transcript (it appends a "new
  conversation" notice), so `mid`s never restart on a reset and the epoch stays. The epoch is
  the first 8 hex of SHA-256 over the transcript's first line, and that line carries a random
  `epoch_seed`, so two transcripts of the same name never share an epoch. An empty or missing
  transcript has epoch `00000000`. Messages and `message_created` carry `(thread_epoch, mid)`. A client
  whose stored epoch differs drops its copy of that thread and reloads it, and
  `messages?after=` with a stale `epoch=` gives `409 epoch_changed`.
- **Build note:** `messages?after=` must not walk the whole history. If reading the stored
  history needs a full scan per call today, 0.7.1 adds an index from `mid` to file offset.
  That's a build-time detail, not an API change.
- **Turns:**
  - Every send carries a `turn_id` (8–64 of `[A-Za-z0-9_-]`, made by the client; window
    sends get one made by the server).
  - The agent's reply messages carry the `turn_id` they answer.
  - A `turn_id` seen in that client's last 200 turns returns the original `mid` with
    `dup: true` and starts nothing (`bridge.py` turn dedup).
  - `turn_delta` events carry `(turn_id, n)`, and the client drops any `n` at or below the
    last it saw.
  - A finished turn is a stored message, so missed deltas don't matter after `turn_ended`.
- **Pending decisions** are in the snapshot (`pending`, `needs_you`), which a reconnecting
  client reloads, matching the companion app re-sending pending approvals.
- **The companion app's 24 h outbox** isn't needed on Orchestrator's side (R1): the phone fetches by
  `mid` from Orchestrator's stored history, so nothing has to be held for it. The companion app's own
  phone-side outbox keeps working as it does today.
- **Backoff** (design 15 §8): 1, 2, 4 … 30 s with ±20 % jitter, reset on a network change.

## 5. Migration and the companion app

### 5.1 How the companion app actually connects (B4)

```
iPhone (Secure Enclave, Face ID) ──the companion app E2E channel──▶ the companion app hub ──▶ the companion app desktop (on the PC)
                                                                         │ 127.0.0.1
                                                                         ▼
                                                                   Orchestrator
```

- **Today:** the companion app desktop does every GET and SSE with the shared token
  (the companion app's client). The phone signs `legacy-prefix|…` strings and the companion app
  desktop forwards them. That all keeps working byte for byte.
- **On v1,** the companion app pairs **one v1 client** (§1.3, "Phone (companion app)"):
  - `read_key`: The companion app desktop's own on-PC key, for reads, SSE, stops and tidy-up;
  - `sign_key`: a **fresh** Secure Enclave key on the phone, separate from the legacy
    business key (R2), for every intent.

  the companion app desktop forwards intents unchanged. Orchestrator verifies the phone's signature,
  and the companion app holds no authority.
- **Off the PC means as a companion-app phone only** (the user's decision; R14). Orchestrator opens no
  port beyond 127.0.0.1. Tailscale is dropped.

### 5.2 The legacy routes

- **`/api/business/*` stays byte for byte:** the same token, signing strings, errors, events,
  snapshot and nonce store. Its handlers become thin adapters that build a `ClientProof` from
  the verified legacy signature and call the same core as v1. The
  `business_feed_routes_are_read_only` test is unchanged.
- **Legacy phones stay legacy-only clients** (§1.1). Revoking one in the Clients pane revokes
  its legacy key. A v1 client is separate, with its own keys.
- **Mapping for when the companion app moves:**

  | Today | v1 |
  |---|---|
  | `GET /api/business` | `GET /workspaces` |
  | `…/{ws}/snapshot` (rev, ETag) | `GET /workspaces/{ws}/snapshot` (same body) |
  | `…/{ws}/events` | `GET /events?ws={ws}` (same event names) |
  | `…/attachment/{item}/{name}` | `GET …/queue/{item}/attachments/{name}` |
  | `decide` | `POST …/queue/{item}/decision`, `intent:decide` |
  | (planned) `decide_batch` | `POST …/queue/decisions`, `intent:batch` |
  | `revise` (unsigned) | `POST …/revisions`, `intent:revise` (now signed: S6) |
  | `pause` (unsigned or signed) | `PUT …/pauses/{t}`: req → `by:"client"`, intent → `by:"user"` |
  | `unpause` | `PUT …/pauses/{t} {paused:false}`, `intent:control` |
  | `manual/{item}/file` | `POST …/queue/{item}/files` |
  | `manual/{item}/done` | `POST …/queue/{item}/done`, `intent:done` |

- **orchestrator-api.md** gets a v1 section in each release that ships v1 routes, per the
  HANDOFF rule.
- **Retirement is now decided** (§9.10): the legacy business key and `biz.decide` are
  dropped on the companion app's side, and the legacy routes go in the first release after the companion app's
  `the companion app's status note` says it has moved to v1. The plan is in §8, "Retiring the legacy
  routes". Until then they keep working byte for byte.

## 6. Agents' side and enforcement

Agents keep their MCP tools and never get a client, a scope, or a tool that touches clients.
The shared token keeps gating the internal `/api/*` routes and the legacy feed only.

1. **A proof type.** Protected functions take `By::Window` (built only in `main.rs` IPC) or
   `By::Client(ClientProof)`. `ClientProof` has a private constructor in `api/auth.rs` and
   is built only after the checks in §1.5 or §1.6. **As built** there are two proof types:
   `ClientProof` (= `ClientProof<Signer>`: request auth, and every intent but "you" chat;
   its `kind()` is `ProofKind::Request` or `ProofKind::Intent`) and, from 0.7.2b,
   `ClientProof<Chat>` (a verified `chat` or `chat_op` intent, below). There is no
   `ClientProof<Intent>`: an intent-only action is intent-only at its route (`Auth::Intent`
   in `ROUTES`; request auth gets `401 intent_required` before the function runs), and the
   functions a request proof may not drive check `By::may_start()` or `By::is_intent()`.
   `mcp.rs` can construct neither type.
2. **One route table.** `api/routes.rs` has `ROUTES: [(method, path, scope, auth, release)]`.
   The router and the §3 tables are checked against it.
3. **Tests:**
   - **`v1_refuses_agent_credentials`.** Start a server, create a thread so a live MCP secret
     exists, then for **every** `ROUTES` entry send: (a) `X-Orch-Token`; (b) the MCP secret
     header; (c) the MCP secret as `Authorization: Bearer`; (d) an `Orch-Sig` header whose
     `sig` is an HMAC of the string under the token; (e) the same under the MCP secret; (f)
     `?t=<token>`. Each must answer 401, and the state `rev`, the audit log and the event
     output must be unchanged.
   - **`mcp_tool_set_is_exactly_the_allowlist`.** The full MCP tool name set equals a
     committed list, `MCP_TOOL_ALLOWLIST`. Any new tool fails until it's reviewed and added
     (R10). This replaces the name-substring denylist.
   - **`client_proof_is_built_only_in_auth`.** `ClientProof` is constructed only in
     `api/auth.rs`, and `By::Window` only in `main.rs`.
   - **`v1_has_no_window_only_route`.** No `ROUTES` entry reaches an op marked window-only
     in `IPC_COVERAGE`.
   - **`intent_routes_refuse_request_auth`.** A valid `Orch-Sig` alone, from a client with
     every grant, gets `401 intent_required` on every intent route.
   - The existing `http_api_has_no_route_to_queue_decisions` keeps guarding `web.rs`. v1
     lives in `src/api/`, where every protected call needs a `ClientProof`.
4. **No real pushes in tests** (R11). The notifier is a fake in `cfg(test)` and in any
   instance where `ORCH_HOME` is set and isn't the default data dir, unless a test opts in
   to the fake recorder. No test reaches the real the companion app.

## 7. Full-parity mobile client (future, design only, inside the companion app)

The user's goal is an app that syncs exactly with the PC: every feature, all workspaces,
every message the same on both. **It stays design-only until the user says go, and it lives
inside the companion iPhone app** (the user's decision; connection design §6).

### 7.1 What v1 already guarantees for it

| # | Guarantee | Where | From |
|---|---|---|---|
| G1 | Every window op is classified, and new ones fail the build until they are | §3.8 | 0.7.0 |
| G2 | State is exact after any reconnect: snapshots with `rev`, 304 when unchanged | §4 | 0.7.1 |
| G3 | No message is missed or doubled: per-thread `after=<mid>`, `turn_id` dedup, `(turn_id, n)` deltas | §4 | 0.7.1 |
| G4 | Full history for all granted workspaces, paged by `mid` | §3.3 | 0.7.1 |
| G5 | Live both ways: a phone send appears in the window as `message_created` with its origin, a PC send appears on the phone, and agent output streams as `turn_delta` | §3.9 | 0.7.1 |
| G6 | Attachments and images: queue attachments with thumbnails, and inbox drops | §3.5 | 0.7.1 / 0.7.2 |
| G7 | Decisions, resume and "you" chat with Face ID, never queued offline (the 120 s grant) | §1.6 | 0.7.2 |
| G8 | Off-LAN as a companion-app phone only | §5.1 | today's the companion app path |

**After 0.7.2 the phone can do everything the companion app's Business tab does today, plus read and
chat in every workspace**, as a companion-app phone desktop as the gateway, with no new transport.
After 0.7.2b and 0.7.3 it reaches every window feature except the "never" list below.

### 7.2 What full parity still needs (each needs a go-ahead)

- **Now scheduled** (the user's decisions, §9.4–9.6): the 0.7.2b phone gaps ("you"
  chat ops, permission prompts, media read, uploads, kill switch off, handoff, model choice, task
  lists, documented limits, `instance.json`), and 0.7.3 settings, spend and budget with
  Face ID (§8). Admin stays "do this on your PC", with a button that brings the window to
  the front.
- **Resumable uploads** (design 13 §11) and content-addressed blobs stay cut (C6). 0.7.2b
  uploads are single requests of at most 25 MB.
- **Optionally, an end-to-end session from phone to Orchestrator** (§8 Later-A), if the companion app
  desktop shouldn't see plaintext. In the gateway model it does (§1.8).
- **Never on the phone:** enrolling clients or widening scopes, turning on phone decisions,
  the API key, setup, and opening files on the PC. The reason is the agent threat model,
  not effort.

### 7.3 Inside the companion app: the trade-off

| | Inside the companion app (chosen) | A separate app |
|---|---|---|
| Pairing, Secure Enclave, Face ID | reused (design 13 §5b) | written again |
| Off-LAN, push | the companion app's direct link and APNs, already red-teamed | a new path and a push server, which Orchestrator doesn't want (no outbound) |
| Conflicts | design 14 §6 "Not doing: multi-device sync"; design 13's "no image message type" (the eyes rule); both need exceptions scoped to the Orchestrator tab | none |
| Coupling | ships on the companion app's schedule, inside the companion app's trust boundary | independent |

Inside the companion app the tab keeps its own `sign_key` (R2), so the companion app's own approvals and
Orchestrator decisions can't be confused.

## 8. Build plan

There are three releases, following the review's plan with two deviations: `chat` joins
0.7.1 (the user's decision), and reads include whole-workspace state. Revision 3 adds two
phone-parity releases after them, **0.7.2b** and **0.7.3** (the user's decisions, §9.4–9.6). Each release ships
alone, keeps `/api/business/*` byte-identical, updates orchestrator-api.md and the
CHANGELOG, and can be reviewed alone.

**Code:**
- `src/api/mod.rs`: the router at `/api/v1`.
- `src/api/routes.rs`: `ROUTES` and `IPC_COVERAGE`.
- `src/api/auth.rs`: header parsing, checks and `ClientProof`.
- `src/api/clients.rs`: the registry.
- **UI:** a Settings → Clients pane, the pairing view, and (0.7.2) the native Allow dialog.
- **Test helper:** a reference Python signer in `tests/`, with no SDK and no CLI (C5).

### 0.7.0: the foundation (a pure refactor, no new routes)

- **Build:**
  - `By`/`ClientProof` threaded through the protected functions;
  - explicit `ws` on the IPC read paths;
  - `ROUTES` (empty), `IPC_COVERAGE` and its strict test;
  - the `v1_refuses_agent_credentials` harness. In 0.7.0 it runs **only over the legacy
    signed routes** (`decide`, `unpause`, `manual/…/done`), plus a check that a signed
    `pause` accepts no agent credential as a signature. The internal routes take the token
    by design (N4). From 0.7.1 it covers every v1 route as each is added;
  - `MCP_TOOL_ALLOWLIST`;
  - legacy-phone hardening: constant-time compares (R4), a nonce cache that refuses rather
    than evicts (R5), the start + 1 s rule, and `deny_unknown_fields` on the phone bodies
    (R8), where any of these is missing today;
  - the test notifier fake (R11);
  - `docs/api-vectors.json` with the legacy vectors (R13).
- **Tests:**
  - every existing test passes unchanged;
  - the legacy decide, unpause and done give the same results and audit lines as 0.6.8;
  - `IPC_COVERAGE` is complete;
  - the tool allowlist matches;
  - `ClientProof` is built only in auth;
  - a nonce-cache flood gives 429 and no eviction;
  - a ts before start + 1 s is refused on the legacy routes;
  - no test sends a real push.

### 0.7.1: clients, reads, stop, act, chat

- **Build:**
  - the client registry and paste pairing (§1.3), with the announcement on the never-muted
    channel;
  - revoke, and `DELETE /clients/me`;
  - per-workspace grants, with only the scopes `status`, `read`, `stop`, `act` and `chat`;
  - request auth (§1.5);
  - every 0.7.1 route in §3;
  - SSE live events with visibility rules and redaction on read;
  - message `mid` and `turn_id`, and `turn_delta`;
  - errors, pagination and 429;
  - "via client" for unsigned messages;
  - vectors for `req` and `enroll-pop`.
- **Tests:**
  - vectors: `req`, `enroll-pop`, the label set is prefix-free, high-S verifies, and
    nothing keys on signature bytes;
  - header parsing: every malformed field, a repeated header and stray spaces give
    `bad_auth_header`; `X-Forwarded-For` is ignored; any `Origin` gives 403;
  - the ts window (−120 / +5), a nonce replay, start + 1 s, and revoked or unknown clients;
  - **`v1_refuses_agent_credentials` over every v1 route**;
  - pairing:
    - a wrong or expired challenge, equal keys and unknown fields are refused;
    - the challenge never appears in hub output, logs or state.json (B3);
    - the fingerprint vector holds;
    - the name comes from the window;
    - the announcement goes out during busy mode and with digests on;
  - grants:
    - `read` in A but not B gives 404 for B, and no B events;
    - `status`-only gets counts and no text;
    - scopes from later releases can't be granted;
  - `PUT /kill-switch` from a client granted only A touches only A (S8);
  - `queued/{id}/now` and `DELETE` on another client's or the window's message give 404;
    `now` in a paused business workspace gives `workspace_paused` and the message stays
    held (N1);
  - nonces: 10,000 signed GETs don't fill the cache, and a full cache still lets a stop
    through (N2);
  - recreating a thread changes `thread_epoch`, and a stale `epoch=` gives `epoch_changed`
    (N3; `orch_reset` keeps the transcript, so it keeps the epoch: see §4);
  - `DELETE /clients/me` from the `read_key` of a client with a `sign_key` gives
    `intent_required` (N5);
  - `chat` can't be granted for `"*"` (S3);
  - a status-only client's `kill_switch` event has no `text`;
  - a revoked client's request gets `revoked_client`;
  - an unsigned pause gives `by: "client"` and never `"user"` (S7);
  - an unsigned send doesn't run in a paused business workspace, and is recorded "via
    client" (B1);
  - Needs you: a non-alert done works, an alert done gives `intent_required`, and
    `decision`/`manual` entries give `use_queue_route`;
  - `stuck` text never reaches a push;
  - events with no workspace go only to `"*"` read clients (S9);
  - redaction on read: add a secret after a message mentions it, and the read is redacted;
  - suspect, not locked: 50 bad signatures, then a valid one still passes, and one heads-up
    is raised (S1);
  - resume:
    - `after=<mid>` returns exactly the missed messages;
    - a duplicate `turn_id` gives `dup: true` and no second turn;
    - a delta with `n` at or below the last seen is dropped by the reference client;
    - a 304 on an unchanged `rev`;
  - the v1 snapshot equals the legacy snapshot;
  - `/search` without `ws` is filtered (N4).

### 0.7.2: phone-signed intents (the companion app parity)

- **Build:**
  - intents (§1.6) for decide, batch, revise, control, done, inbox, need, resolve and "you"
    chat;
  - the `decide` scope (it needs a `sign_key` and the switch on);
  - the native Allow dialog with the injected-input check;
  - the revision rule;
  - the legacy routes rewired onto the same core;
  - vectors for every intent kind;
  - the orchestrator-api.md v1 section, so the companion app can move.
- **Tests:**
  - vectors for every kind, and every intent route refuses request auth;
  - `stale_view` on any hash change, and the approval records the signed hash;
  - an item changed after approval is void;
  - a reference phone client that recomputes `payload_hash` refuses a fake server's
    reworded item (B2);
  - grants: a ts older than 120 s or more than 5 s ahead is refused; the nonce is marked
    before running, so a crash in the middle doesn't allow a replay;
  - a batch is all-or-nothing;
  - a revision made by another client gives `foreign_revision` (S6);
  - the decisions switch off gives `decisions_off` on every intent;
  - a signed pause gives `by: "user"`; a signed resume for a client granted only A touches
    only A;
  - a "you" chat runs in a paused business workspace;
  - `force` is window-only;
  - **the native Allow (X1, review-072a)** types nothing and enrols no client for any of
    these, from another thread and from another process: `WM_KEYDOWN` of the right keys
    (sent and posted), `WM_CHAR`, `WM_IME_CHAR`, `WM_UNICHAR`, `WM_SETTEXT`, `WM_PASTE`,
    `EM_REPLACESEL`, UIA Value and MSAA `put_accValue` on the entry (which has no Value
    pattern); then `BM_CLICK`, UIA Invoke and `WM_COMMAND` (IDOK and Allow's own id) on
    Allow; and Enter on open. Keystroke redirection (review-072a-rr1): focus starts on
    Cancel, which is the default button; keys type nothing for 1 s after activation or
    entry focus (a unit test of that timing rule, and a window test with keys counted as
    hardware); a re-activation or entry focus clears the entry; Enter in the entry with
    the right fingerprint typed doesn't submit. The source filter takes only
    `IMDT_KEYBOARD` with `IMO_HARDWARE`. Under test the dialog also refuses a desktop
    named `Default`. Allow (review-072d): with the right fingerprint typed, `BM_CLICK`,
    `WM_COMMAND` (both ids, sent and posted), Space, and sent or posted mouse clicks submit
    nothing (the status line stays empty), and the cross-process attack submits nothing
    either; the click filter takes only `IMDT_MOUSE`/`IMDT_TOUCHPAD` with `IMO_HARDWARE`;
    with clicks counted as hardware, a button-up alone, one off the button, or a program's
    up after a real down does nothing, and a down plus up enrols; moving the dialog or
    resizing Allow clears the entry; a posted click doesn't focus the entry.
    `SendInput` is covered by the origin filter's test (`IMO_INJECTED` refused): injected
    input only reaches the user's own desktop. A wrong typed fingerprint never matches
    (unit test). These tests open the dialog **only on a hidden desktop made for the
    test**, are `#[ignore]`, and need `ORCH_UI_TESTS=hidden`; under test the dialog
    refuses to open on the input desktop.

    Typing the phone's fingerprint with the real keyboard enrols (a manual step in the
    release checklist);
  - an intent on the wrong route gives `bad_signature`;
  - a `need` intent over changed entry text gives `stale_view` (S1);
  - answering an alert entry without an intent gives `intent_required` (S4);
  - `kill_off` is refused as an action, and `PUT /kill-switch {on:false}` gives 404 (S2);
  - a `hash_v` 1 item gives `old_hash_version`;
  - self-revoke of a client with a `sign_key` needs an intent (N5);
  - the legacy results are unchanged and the legacy nonce store is untouched.
- **Red team** (playbook §2 stage 3, before 0.7.2 ships): besides the usual intent and
  scope probes, try to type into the native Allow dialog **with UIAccess-injected input**
  from a same-user process (§1.8), and try keystroke redirection (open the dialog while
  the user types a dictated line). Report what got in, and whether the dialog or a
  mitigation outside it (for example, refusing to open while a UIAccess process runs)
  should close it. Also try to get past the cover check (§1.3 step 5): a cover shown only
  between the 100 ms checks, one dropped in a low-level mouse hook at the click, and
  anything that makes the dialog unreadable without a window above it.

**Added to 0.7.2 from the companion app's review** (`an external review`;
built by api-072; C4 and C5 are bugs in shipped 0.7.1):
- **C3:** `decide` can be ticked only for a client whose `CLIENT_ENROLLED` audit line records
  the native Allow dialog (`allow=native`). A client enrolled through 0.7.1's WebView Allow
  must pair again, with Replace. Test: a 0.7.1-enrolled client, after the upgrade, can't be
  granted `decide`; mutation: dropping the audit check fails it.
- **C4:** every event the server computes a workspace for carries `ws` in its `data`
  (`turn_delta`, `message_created`, `turn_ended`, `message_edited` and the feed events;
  `thread_changed` is never sent), so one stream can serve all workspaces. Test: two workspaces' orchestrators
  streaming at once are told apart by `ws`.
- **C5:** redaction of `turn_delta` is stateful per turn: the scrubber runs over the
  accumulated text and holds back the last `max_secret_len − 1` characters until the next
  chunk or `turn_ended`, then sends the redacted suffix. Test: a vault secret split at every
  offset across two and three chunks never appears in any delta; mutation: scrubbing per
  chunk fails it. Fixed in review-072-sse: the held suffix is sent even when `?types=` leaves
  out `turn_ended` (the scrubber runs before the type filter). **Fails closed:** a stream
  sends a turn's deltas only while it has seen all of them from `n = 1` with no gap. A turn
  the stream joined mid-way, one with a gap in `n`, every turn open when the stream lags
  (`resync`), and the least recently used turn when more than 64 are open send no more
  deltas until `turn_ended`; their held text is dropped, never sent. The turn's text is
  still in `message_created` and the page.

### 0.7.2b: the phone gaps (design; build after 0.7.2 ships)

The gaps the iPhone plan found (§3 of a private planning doc, not in repo), closed in one release on top of
0.7.2. Nothing in 0.7.2 changes: its labels, field lists and routes stay byte for byte, and
every addition here is a new kind, a new label, a new route or a new optional field.

**Threat model, in two lines.** An agent on the PC holds every on-PC key (`read_key`, the
shared token, MCP secrets) and can script the webview. It must not gain "you" status, a
decision, a resume or a widened permission through anything below. A stolen phone with
the Orchestrator tab **unlocked** can do what the user can do from the tab until it locks
(the cost of decision 7, stated below).

#### Phone chat as "you", and one Face ID per tab session (tab decisions 7–8)

**The user's tab decisions (§9.7–9.10) change how often the phone shows Face ID, not what the
API checks.** Face ID unlocks the Orchestrator tab once; while the tab stays unlocked,
approvals, resuming, settings and chat to a paused workspace need no further prompt. The tab
**locks when the user leaves the tab** (to another the companion app tab or out of the app), **after 15
minutes with no user input**, and **30 minutes after it was unlocked** whatever happens (the
session cap, the user's decision 12).

**What the API assumes: nothing about prompts.** Every intent is still signed by the phone's
`sign_key` (`orch_sign_key`), with its own `ts` and nonce, over fields the phone showed and
recomputed. The server can't tell, and doesn't need to know, whether Face ID was shown for
this signature or at tab unlock. "A phone signature" is the guarantee (§0.2); "Face ID per
signature" was a phone policy, and it becomes "Face ID per tab session".

**On iOS (for the companion app):** `orch_sign_key` keeps its access control (`.privateKeyUsage` +
`.biometryCurrentSet`, `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`, no passcode
fallback). At tab unlock the tab evaluates one `LAContext` and passes it as
`kSecUseAuthenticationContext` to each signature, so the key signs without a prompt for that
session. It calls `invalidate()` on that context:
- when the user leaves the Orchestrator tab, for another the companion app tab or out of the app;
- after 15 minutes with **no user input** in the tab (a streaming reply or a new event isn't
  input);
- 30 minutes after unlock, even in continuous use (**the session cap**, the user's
  decision 12; Face ID again after it);
- on unpair and on any `401 revoked_client`.

A new biometric enrolment on the phone voids the key (`.biometryCurrentSet`), and the user
pairs again. Nothing else changes: the tab still shows each item, recomputes its hash and
refuses to sign on a mismatch. **This overrides red-team M3** ("a fresh `LAContext` per
signature, reuse duration 0"), by the user's decision 7.

**Rules for the session context** (so nothing signs silently):
1. **One tap per signature.** Every intent is signed only from a tap by the user on that
   intent's own control in the tab: Approve or Reject on the item's card, Send in the
   composer, Allow or Deny on the prompt's sheet, and so on. Nothing signs on load, on an
   event, on a timer, or in a batch the user didn't tap (a batch is one tap on the batch
   card, which lists every item).
2. **The context belongs to the tab and to `orch_sign_key` only.** It's held by the tab's
   view model, never stored, never passed to any other key, module or process.
3. **Nothing outside the tab can sign.** The companion app's own assistant and model, Siri and App
   Intents, Shortcuts, notification actions, widgets, Live Activities, deep links and URL
   schemes can at most **open** the tab on the right screen; the user then taps. A test in
   the companion app's suite checks that no entry point other than a tab control reaches the signer.
4. **The Share extension** ("Send to Orchestrator", `inbox`) runs in its own process and
   can't use the tab's context: it evaluates a fresh `LAContext` with Face ID **every
   time**.
5. The companion app's A5 red team covers these rules (silent signing from every entry point above).

**The honest security cost.** Before, each approval needed the owner's face. Now **anyone
holding the phone while the tab is unlocked** (phone unlocked, the Orchestrator tab on
screen, touched in the last 15 minutes, and unlocked less than 30 minutes ago) can approve
and reject, resume, clear the kill switch, answer permission prompts, chat as the user in
paused workspaces, and from 0.7.3 change settings and spending, with no further prompt,
until the tab locks. That's a snatch-while-in-use attack; a phone found locked, or on
another tab or app, needs Face ID again. What still holds: no agent on the PC, no the companion app
server and no companion can sign; every intent binds the exact item and hash and needs a
tap; the session cap bounds how long a snatched session lasts. If the user later wants a
tighter line, the tab can ask for a fresh Face ID for spend changes only; the API needs no
change for that.

**If the phone is lost or stolen** (the procedure; it goes in the tab's Settings row and in
`docs/phone-client-protocol.md`):
1. **At the PC:** Orchestrator → Settings → Clients → revoke the phone's v1 client ("Phone
   as a companion-app phone"). Until the legacy routes are removed, **also revoke its legacy phone
   pairing**: it's a separate client, and a v1 revoke doesn't touch it. In the companion app, revoke the
   phone device too, which closes its channel.
2. **Away from the PC:** any other paired client with `stop` (a Stream Deck button, a script
   on another device, the companion as a companion-app phone desktop) can turn the phone switches off
   in every workspace (`PUT /workspaces/{ws}/phone {decide:false}`, and from 0.7.3
   `{settings:false, spend:false}`), turn the app-wide pair off (0.7.3:
   `PUT /phone {settings:false, spend:false}`), turn the kill switch on and pause
   workspaces. Turning any of them back on needs the window. With all three switches off,
   per workspace and app-wide, the phone can sign nothing that changes anything except a
   pause or a self-revoke.
3. **A session already unlocked** on the stolen phone lasts at most until it locks: leaving
   the tab, 15 minutes without input, or the 30-minute cap. Step 2 stops it sooner.
4. **Afterwards:** pair the new phone (or the same one after a biometric change voided its
   key) at the PC, marked as **replacing** the old client, and turn the switches back on in
   the window.

**The chat-only key is no longer needed, and is dropped.** Decision 5 (a no-Face-ID chat
key) assumed Face ID per message. With the tab behind Face ID, every chat happens inside an
unlocked session, where `orch_sign_key` signs "you" chat with no prompt. A second key would
add a second enrolment, a second key to revoke, and a key usable while the tab is locked:
more risk, nothing gained inside the tab. Its only gain would be chat from outside the tab
(a notification reply, Siri) without Face ID, which isn't planned. So there's **no
`chat_key`, no v2 bundle and no chat-key labels**: pairing stays the 0.7.1 bundle with
`read_key` and `sign_key`. The companion app's C2 (enrolling the chat key) falls away with it. **The
user decided this** (§9.11): it supersedes decision 5.

**Phone chat in a paused workspace** (decision 8): a "you" message is a 0.7.2 `chat`
intent, which runs in a paused business workspace. It's signed inside the session, so the
Face ID requirement is satisfied while the tab is unlocked, as the user decided. Running in a
paused workspace is a resume in effect (external review C1.2), and here it's always backed by the
session's Face ID.

**"You" for the other chat writes: kind `chat_op`** (label `orch/v1 chat-op\0`, `sign_key`).
0.7.2's `chat` kind covers sending only, and its field list doesn't change. `chat_op` covers
the rest, on the existing routes, scope `chat` (and `decide` granted, as for `chat`):

| `op` | Route | `ref` | `subject` (what the user saw) | `text` |
|---|---|---|---|---|
| `edit` | `PATCH …/threads/{t}/messages/{mid}` (0.7.1 edit rules, own last message) | the `mid` | the thread's `thread_epoch` | the new text |
| `answer` | `POST …/questions/{id}/answer`: an ordinary agent question only | the question id | `question_hash`: `sha256hex(lp(count) ‖` per question `lp(header) ‖ lp(question) ‖ lp(multi_select) ‖ lp(option count) ‖` per option `lp(label) ‖ lp(description))`, over typed fields in raw UTF-8 (below) | the `answers` JSON exactly as sent |
| `need_answer` | `POST …/needs/{id}/answer`: a non-alert entry **with no questions** only (one that carries questions gives `409 use_questions_route`: answer it with `answer`) | the entry id | `sha256hex(title "\n" tldr "\n" why)`, as for `need` (S1) | the `answers` JSON exactly as sent |
| `thread_create` | `POST /workspaces/{ws}/threads` | `name "\n" backend "\n" model "\n" effort` (unused ones empty) | empty | the task |
| `handoff` | `POST …/threads/{t}/handoff` | empty | empty | empty |

Signed after `label ‖ lp(install_id) ‖ lp(client)`:
`lp(ws) lp(op) lp(thread) lp(ref) lp(subject) lp(sha256hex(text)) lp(ts) lp(nonce)`
(`thread` is empty for `thread_create`, `answer` and `need_answer`). The op is the
route's, never the body's. **Bodies** (as built): `edit` `{text, subject}`, `answer` and
`need_answer` `{answers, subject}`, `thread_create` `{name, task?, backend?, model?,
effort?}`, `handoff` `{}`. The server verifies the signature over the body's `subject`, then
recomputes it from the current state: a different question or entry text gives `409
stale_view`, a different `thread_epoch` gives `409 epoch_changed`, and nothing runs (§1.6,
"the phone's view travels in the body"). §1.6's check order applies, including the
decisions switch. "You" chat (`chat` and `chat_op`) needs `chat` **and** `decide` in the
workspace (0.7.2's `chat` checked only `decide`; fixed in 0.7.2b). Until model choice ships
(`GET …/models`, below), a `thread_create` with a non-empty `backend`, `model` or `effort`
gives 400 after the signature check; the signed `ref` already carries them.

**`question_hash`** is built from the typed fields the phone decoded and shows, never from
the response's raw bytes (JSON decoding doesn't keep them, and hashing them would mean
signing a server string):
`sha256hex(lp(count) ‖ for each question in order: lp(header) ‖ lp(question) ‖ lp(multi_select) ‖ lp(option count) ‖ for each option in order: lp(label) ‖ lp(description))`.
`count` and `option count` are decimal; `multi_select` is `0` or `1`, and empty when the
question has no such field; an absent `header` or `description` is the empty string; text
is raw UTF-8 with no normalisation. The server builds the same from the stored question.
Vectors (0.7.2b): non-ASCII text, a `\n` inside an option label, and an empty description.
A question whose fields aren't all text (a number for a label, say), or that lacks
`question` or an option's `label`, isn't signable: `403 window_only`. JSON `null` counts as
absent.

**Hashed fields are served whole** (review rr2 LOW): `GET …/questions` and `GET …/needs`
serve every field `question_hash` and the entry-text hash cover (title, tldr, why, and
each question's header, question, labels and descriptions) unclipped, unlike event text.
An entry whose hashed text is over 512 KiB (`PHONE_HASHED_MAX`) is listed with
`too_long_for_phone: true`, and every intent on it (`chat_op` `answer` and `need_answer`,
and 0.7.2's `need`) gives `409 too_long_for_phone`: answer it on the PC. Text the server
redacts on the way out (a vault secret inside a question) makes the phone's hash differ, so
such an entry answers `stale_view` on the phone: fail closed, answer it on the PC.

**"Chat by intent only"** (external review C1.5): a client flag, `chat_intent_only`, ticked in the
window at pairing (on by default for "Phone (companion app)") and turned off only in the
window. With it on, every request-auth `chat` write from that client (send, edit, answer,
Needs you answer, new thread, handoff) answers `401 intent_required`, so neither an agent
holding the companion's `read_key` nor a compromised the companion app server can chat as the client.
Uploads and deleting the client's own queued messages stay request auth: an upload says
nothing until a signed send attaches it by hash, and deleting is a stop.
**Phones paired before 0.7.2b (review-072s2a MED 3, sixth session):** they had no flag in
state.json (read as off) and no `CLIENT_CHAT_INTENT` record, so a send signed with their
`read_key` still ran. At startup (`clients_verify`), every unrevoked client that is a
phone (`kind: "phone"` or holding a `sign_key`) with no record gets the flag on and a
`CLIENT_CHAT_INTENT <id> on by=migration` record (read back like the user's own, so it's
once); a program on this PC stays off, and a record the user left (off) wins. Test
`a_phone_paired_before_0_7_2b_gets_chat_by_intent_only_at_startup` (a 0.7.2-style
state.json and audit log); mutations M1–M4.

**The decisions switch in every workspace** (review HIGH). In 0.7.2 the phone-decisions
switch exists only for business workspaces, so in a development workspace every intent
(`chat`, `chat_op`, `permission`, `resolve`, `need`) would answer `decisions_off` with no
way to turn it on, and with `chat_intent_only` the phone couldn't chat there at all. From
0.7.2b:
- **every workspace kind has the switch**, stored per workspace, **off by default**;
- it's turned on **only in the window** (the workspace's settings and, for a "Phone through
  the companion app" pairing, a tick per workspace in the pairing view), and off over the API with
  `stop` (`PUT /workspaces/{ws}/phone {decide:false}`), as for business workspaces today;
- the gate checks it for every kind of workspace; the business-only check is removed, and
  so is `set_phone_decide`'s refusal of other kinds;
- the window says what it allows in a development workspace: *"Your phone can chat as you,
  answer agents' questions and permission prompts, and resolve threads here."*
- Until it's on in a workspace, a `chat_intent_only` phone client can only read there.
- **As built:** an upgrade to 0.7.2b turns the switch off once in every workspace that
  isn't business (a value left from when it was business doesn't turn on by itself); a
  business workspace keeps its own. *Proposed by the builder, built:* changing a
  workspace's kind turns its switch off too (what it allows depends on the kind), with an
  audit line; the user turns it on again in the window. The per-workspace tick in the
  pairing view waits for the QR pairing slice (pairing code isn't touched before then).

**What "you" adds over "via", exactly** (external review C1.1): two things. The message runs in a
paused business workspace, and the agent reads it as the user's own words, with no
"(via <client>)" label (the transcript records `origin: "you"`). Nothing else.

**What "you" chat can't do, guaranteed in code** (external review C1.3, C1.4):
1. **Its own proof type.** A verified `chat` or `chat_op` intent yields
   `ClientProof<Chat>`, built only in `api/auth.rs`. Only the chat functions (send, edit,
   ordinary answer, Needs you answer of a non-alert entry, thread create, handoff) take it.
   The decision, revision, done, inbox, unpause, kill switch, permission, setting-request,
   alert, resolve, revoke, enrolment and settings functions take `&By`, whose client arm
   holds a `ClientProof` (= `ClientProof<Signer>`); each route checks its own intent kind
   (§1.6). **As built** (review-072s2a LOW, corrected): there's no per-kind proof type;
   the two types are `ClientProof` and `ClientProof<Chat>`. A `ClientProof<Chat>` has no
   conversion into `ClientProof` or `By` (no `From`, `Into` or `with_note` on it), so
   passing one to a decision function doesn't compile; `chat_proof_compile_fail` checks
   that, and a source scan checks that `ClientProof` is built only at its known sites in
   `api/auth.rs`. The chat functions take `&dyn Actor` (a `By` or a `ClientProof<Chat>`).
2. **The kind is bound to the route and the key** (§1.6, §1.4): a `chat` or `chat_op`
   signature verifies on no other route.
3. **No text is ever an approval.** A queue item, a revision, a resume, a permission prompt
   or a setting request changes only through its own route and intent. No code path reads
   chat text for approval words, and the agents' tool set (`MCP_TOOL_ALLOWLIST`) has no tool
   that approves a queue item, so "yes, send it" in chat is never an approval.
4. **Answers are filtered.** `answer` and `need_answer` refuse permission prompts, effort
   prompts, setting requests, cross-workspace messages and alert entries (`403 window_only`
   or `401 intent_required`).
5. **It widens nothing.** No chat op touches grants, switches, flags, keys or settings.

So **chat can't trigger an outbound action without its own decision**: in a business
workspace every outbound action is a queue item that only a `decide` intent approves, and
the kill switch and pauses still hold execution. In a development workspace an agent may act
on a "you" message within that workspace's permission level, exactly as it does on a message
typed in the window. A test per verb is listed below.

#### Permission prompts with Face ID

- `GET …/questions` now lists permission prompts as
  `{id, thread, kind: "permission", tool, input, input_clipped}` (`input` is the window's
  preview, at most 8,000 bytes; `tool` and `input` are tainted).
- `POST …/questions/{id}/permission` `{choice: "allow" | "deny", reason?, input_hash}`,
  scope `decide`, `intent:permission`. Signed:
  `lp(ws) lp(prompt_id) lp(thread) lp(tool) lp(sha256hex(input)) lp(choice) lp(sha256hex(reason))`.
  The phone hashes the `input` bytes it showed and sends that hash as `input_hash`; the
  server verifies the signature over it, then compares it with its stored preview's hash,
  so a fake server's reworded preview gives `409 stale_view`. `thread` and `tool` are the
  stored prompt's (`thread` is `orchestrator` for a workspace's orchestrator).
- **"Always allow" stays PC-only**: there's no such `choice` (400), and the 0.7.1 answer
  route still gives `403 window_only` for permission prompts.
- If `input_clipped` is true, `allow` gives `409 too_long_for_phone` (the user couldn't see
  all of it); `deny` still works. **`input_clipped` comes from the length of the tool's real
  input** (its serialised preview before clipping is longer than the 8,000-byte limit),
  stored with the prompt when it's raised. It's never inferred from the preview's text, so
  an agent writing "…[n more chars]" into its input can't fake it either way.
- First answer wins (window or phone): later ones get `409 already_answered`. A deny's
  `reason` reaches the agent as "The user denied this action: <reason>".
- Effort prompts stay `403 window_only` until 0.7.3 (they change a setting).

#### Media: fetch and upload

- **Ids.** Every message that showed media (`show_media`, or a user message with pasted or
  attached files) lists `media: [{id, ext, size, caption}]`. The id is `<mid>` for an
  agent's `show_media` and `<mid>.<i>` for a message's i-th attachment; it's resolved only
  through the stored transcript, **never** from a client-given path.
- **Fetch:** `GET …/threads/{t}/media/{id}?size=thumb|full&epoch=`, scope `read`.
  - Only `MEDIA_EXTS` files that still exist as regular files; symlinks and junctions are
    refused, **so are files with more than one hard link** (`nNumberOfLinks > 1` from
    `GetFileInformationByHandle` on the opened handle), and so is any file under the app's
    data dir except its own uploads. The checks run on the opened handle, not the path.
  - `thumb`: images only, JPEG of at most 512 px (the queue's thumbnailer); otherwise
    `415 no_thumbnail`.
  - `full`: at most 200 MB (`413 too_large`), in single `Range: bytes=a-b` requests
    (206), each response at most 768 KiB (the response cap, below). `ETag` is the file's
    SHA-256, cached by path, size and mtime.
  - SVG is served `application/octet-stream` with `Content-Disposition: attachment`: the
    tab never renders it in a web view. PDFs render with PDFKit.
  - Media isn't redacted (a picture can't be): a screenshot with a secret in it reaches the
    phone, as it reaches the window today.
- **Upload:** `POST …/threads/{t}/media` `{name, data}` (base64), scope `chat`, request
  auth. It returns `{id: "u_<10 Crockford>", sha256, size}`, and the id can then go in a
  send's `attachments` in that workspace (via or "you").
  - At most 25 MB a file (body cap 35 MiB), 200 MB per client per day, and 50 unattached
    uploads per client. Unattached uploads go after 24 h.
  - Types: `MEDIA_EXTS` without `svg`, plus `txt`, `md`, `csv`, `json`. The phone converts
    HEIC to JPEG first. `name` is 1–96 of `[A-Za-z0-9._ -]`, no leading dot, no `..`; the
    file is stored under its id, never under its name.
  - The `chat` intent hashes attachments by their `sha256`, which the phone
    computes itself from the bytes it sent.
- **As built (slice 2, seventh session; `src/api/v1_media.rs`):**
  - Listed messages (`messages?`) carry `media: [{id, ext, size, caption}]`: `<mid>` for
    `show_media`, `<mid>.<i>` for a user message's i-th attachment **counted from 1**
    (`size` is the stored one, or the file's, 0 if gone); `caption` is tainted. Ids are
    digits only, so they need no encoding.
  - `GET …/threads/{t}/media/{id}?size=thumb|full&epoch=` (`full` by default; another value
    400; a different `epoch` `409 epoch_changed`). The id is looked up in the transcript;
    the stored path is then opened with `FILE_FLAG_OPEN_REPARSE_POINT` and checked on the
    handle: no reparse point or directory, `nNumberOfLinks == 1`, and its final path
    (`GetFinalPathNameByHandleW`) equal to the stored path made absolute with short names
    expanded, so a junction or link anywhere on the way, a subst drive or a share is
    refused; a `MEDIA_EXTS` type; nothing under the data dir **or the config dir** (they
    differ outside `ORCH_HOME`; settings live in the config dir) except a direct child of
    the media folder (files the window saved) or `uploads`. *Interpretation, flagged:* the
    design says "except its own uploads"; the media folder is allowed too, or pasted
    pictures couldn't be fetched. Every refusal is the same `404 no_media`.
  - `thumb`: png, jpg, jpeg, gif, webp (the decoders built in), read from the handle, JPEG
    of at most 512 px; else `415 no_thumbnail`. `full`: `v1_media::serve_range`, one range
    of at most `RANGE_MAX` (= `RESPONSE_CAP`, 768 KiB), `bytes=a-b`, `a-` or `-n`; no
    `Range` gets the first 768 KiB as 206; a second range, a start past the end or any
    other form is `416` with `Content-Range: bytes */<size>`; over `MEDIA_FILE_MAX`
    (200 MB) `413 too_large`. `ETag` is the SHA-256 (from the handle), cached by final
    path, size and mtime. SVG goes out `application/octet-stream` with
    `Content-Disposition: attachment`; every reply has `CSP: sandbox` and `nosniff`. The
    queue's `attachments/{name}?size=full` uses the same `serve_range` (and `thumb` the
    same thumbnailer). **Fixed (review-072b2-s2b LOW 1):** it opened whatever file an agent
    named in `queue_item`, or any entry in a manual task's drop folder, with no checks. It
    now opens through `v1_media::open_attachment`: the same handle checks as media (no link
    or junction, one hard link, final path equal to the path, nothing in the data or config
    dirs but a direct child of media or uploads), any type, else `404 no_attachment`.
    Changes from 0.7.2: an attachment in a workspace under a junction, a subst drive or a
    share, or a hard-linked file, is now 404 on v1 (the legacy
    `/api/business/…/attachment/…` route is unchanged). Test
    `queue_attachments_get_the_media_handle_checks`; mutations F4a–F4e.
  - `POST …/threads/{t}/media {name, data}`: body cap 35 MiB; the file at most
    `V1_INBOX_FILE_MAX` (25 MiB, the inbox's) else `413 too_large`; `name` as designed, else
    400; stored as `uploads\u_<10 Crockford>.<ext>`; `{id, sha256, size}`. 200 MB a day per
    client and 50 unattached uploads per client (`429 rate_limited`, each with its own
    message). An upload no message attached is deleted after 24 h (swept at the next
    upload). The upload list is in memory: after a restart an upload can't be attached by
    its id, and the sweep deletes any `u_…` file in `uploads` over 24 h old that no message
    attached (the window's own uploads have other names and are never touched).
  - A send's `attachments` (request auth and the `chat` intent) take an upload id: only
    the client that uploaded it, in the workspace it uploaded to, before it expires; else
    `404 no_attachment`. An unattached upload can't be attached by its path either (it's
    in the media index only once a message attached it). Once sent, the file is like any
    attached file of that workspace.
  - Tests `v1b2_media_tests` (3); mutations MD1–MD7, MU1–MU9.

#### The kill switch off (app-wide)

- `GET /kill-switch` (`status` on `"*"`): `{on, by, via, resumes: [{ws, name}]}`, where
  `resumes` is the business workspaces whose outbound would run again: not paused on their
  own switch and with phone decisions on (empty while the switch is off; `by` and `via` are
  who turned it on last, `null` while it's off).
- `PUT /kill-switch {on:false, resumes_hash}`, `intent:kill_all`, needs `decide` on `"*"`
  (no `scope`). Signed:
  `label ‖ lp(install_id) ‖ lp(client) ‖ lp(sha256hex(resuming ws ids, sorted, joined by "\n")) ‖ lp(ts) ‖ lp(nonce)`
  (no `ws` field, as with `revoke`); the body's `resumes_hash` is that hash. A different
  set on the server gives `409 stale_view` (checked again inside the write, so a set that
  moves between the check and the write changes nothing). The empty set hashes `""`.
  `{on:false}` with request auth gives `401 intent_required`.
- It clears `outbound_paused_all` only. Per-workspace pauses stay. A business workspace
  whose phone-decisions switch is off gets its own outbound pause set **first**, in the
  same write, so it stays stopped and isn't in `resumes`.
- This revises S2 ("no `kill_off`"): S2's worry was one intent resuming workspaces outside
  the grant. Here the grant is `"*"` and the signature names exactly what resumes.
- `{on:true}` stays `stop`: request auth as in 0.7.1, or a `control` intent
  (`kill_on`) for `by: "user"`.
- **One route, two kinds, picked by the body.** `PUT /kill-switch` is the only intent route
  with two kinds: `on:true` accepts only `control` and `on:false` only `kill_all`. The
  header's `kind` must be the one the body picks, or the reply is `401 bad_signature` and
  nothing happens. Every other intent route keeps exactly one kind (§1.6).

#### Thread extras

- **Task list:** `GET …/threads/{t}` gains `plan: [{content, status}]` (`status` ∈
  `pending`, `in_progress`, `completed`; at most 50 items of 500 bytes, clipped with `…`;
  tainted), and a new event `plan_changed {thread, plan}`. **As built:** the list is the
  one agents keep with the `update_plan` tool (`store.plans`); `app::v1_plan` serves the
  first 50 items, each `content` redacted and cut to 500 bytes including the `…`, any other
  `status` as `pending`, non-text content as `""`, and no other fields. The `thread` rows
  embedded in `GET …/threads` and `GET …/threads/{t}` carry the same clipped list.
  `plan_changed` goes to `read` clients only (not a counter).
- **Handoff:** `POST …/threads/{t}/handoff` `{}`, scope `chat`, request auth ("via") or
  `intent:chat_op` ("you"). It calls the window's handoff. In a paused business workspace
  a request-auth handoff gives `409 workspace_paused` (it starts a turn); a `chat_op`
  handoff runs there, like any "you" message.
- **Model choice:** `GET /workspaces/{ws}/models` (read) lists
  `{backends: [{id, models, efforts}], default}`; `POST …/threads` takes optional
  `backend`, `model` and `effort` from that list (else 400). Business workspaces keep the
  forced `plan` backend. The usage and budget gates apply as in the window.

#### Streamed replies: message boundaries (external review C6)

A turn with tool calls between two assistant messages streamed as one run of `n`. From
0.7.2b `turn_delta` is `{ws, thread, turn_id, part, n, text}`: `part` counts the assistant
messages within the turn from 1 and goes up on each `message_start` (the window's
`draft_reset`); `n` still counts from 1 per turn, across parts. A client starts a new bubble
when `part` changes, drops any `n` at or below the last seen, and after `turn_ended` shows
the stored messages instead.

#### Response size caps (external review C7)

the companion app's link carries at most 1 MiB per phone frame and keeps 768 KiB per response body. So
**no v1 response body is larger than 768 KiB** (`RESPONSE_CAP`), and nothing hashed is ever
cut:
- **List routes** (`messages`, `threads`, `needs`, `queue`, `questions`, `queued`,
  `search`, `schedules`, `lines`, `money`, `setting-requests`) take `?max_bytes=` (default
  and maximum 768 KiB, minimum 16 KiB). The page ends early at the last whole entry that
  fits and returns `next_cursor`.
- **One stored message's `text`** is served whole up to 256 KiB. A longer one comes with
  `text_clipped: true` and its first 256 KiB; `GET …/messages/{mid}/text?offset=` returns
  the rest in pieces of at most 512 KiB. Message text is never signed by the server's
  side, so clipping it is safe.
- **`/state` and `/snapshot`** cap their embedded lists (threads 200, pending items 100,
  Needs you 100, lines 50) and mark a cut list with `"<list>_more": true`; the list routes
  page the rest. Each embedded text field is at most 8,000 bytes, as in events.
- **One queue item** whose body would pass 512 KiB (its payload is hashed, so it can't be
  cut) is listed with `too_large: true` and can be decided only in the window (`409
  too_long_for_phone` on any intent).
- **Media and attachments** (`size=full`) are served only in ranges of at most 768 KiB;
  a request without `Range` gets the first 768 KiB as a 206. Files up to 200 MB.
- A test fills each route with oversized data and asserts every body is at most
  `RESPONSE_CAP`. Mutation: raising `RESPONSE_CAP` in the router but not the lists fails it.
- **The orchestrator's decisions on three open points (2026-11-29, as relayed; not built
  yet):** (1) a page always holds at least its first entry, even one over `max_bytes`;
  (2) every other string field of a served message is clipped to 8,000 bytes via
  `events::clip_cut` (redaction first) and the message says `fields_clipped: true`;
  (3) the router checks every v1 body against `RESPONSE_CAP`, and an oversized body becomes
  `500 response_too_large` plus a log line, never sent cut short.
- **As built (slice 2, fifth session; `/state`, `/snapshot`, queue `too_large`, media
  ranges not yet):**
  - `v1::cap_check` runs on every JSON body in the three places that make one (request
    auth, intents, and `tagged` for the ETag'd bodies), before a reply is stored for a
    nonce retry; over the cap it logs one line and answers `500 response_too_large`.
  - `Ctx::max_bytes` (absent 768 KiB, `MAX_BYTES_MIN` 16 KiB, else `400 bad_request`),
    `Ctx::fit` (each entry measured after `taint::mark` and `v1_scrub`, 1 KiB kept for the
    envelope, always the first entry) and `Ctx::page` (`?cursor=` offset, `next_cursor`).
    `threads`, `needs` (one cursor over `open`, `snoozed`, `done_today`), `GET /needs`,
    `queue`, `questions`, `queued`, `search`, `schedules`, `lines` and `money` (its `lines`)
    page by it; `messages` keeps its mid paging (`more`), keeping the oldest that fit with
    `after` and the newest otherwise.
  - `events::clip_message` on each listed message: `text` over 256 KiB, or over 512 KiB
    once JSON-escaped (ANSI colours take six bytes a character), is cut with
    `text_clipped: true`; it's scrubbed with `v1_scrub` first, so the cut can't split the
    shared token or an MCP secret, then cut through `vault::redact_clip`. Every other string
    at any depth over 8,000 bytes goes through `clip_cut` (scrubbed first) with
    `fields_clipped: true`; a message still over 640 KiB keeps only `mid, kind, sender, ts,
    text, turn_id, origin, tainted`.
  - `GET …/threads/{t}/messages/{mid}/text?offset=` (scope `read`):
    `{mid, offset, text, next_offset, total}` over the same served text (so the listed text
    is its prefix), pieces of at most 512 KiB raw and 704 KiB escaped; `offset` is bytes,
    moved forward to a char boundary; past `total` or not a number is 400, an unknown mid
    404.
  - A Needs you entry is too long for the phone also when the entry as JSON is over
    `PHONE_HASHED_MAX` (so an entry with a huge unhashed field can't break a page); a too-long
    entry is listed with its strings over 8,000 bytes clipped and `fields_clipped: true`.
    `GET /needs` read each workspace's `{open, …}` object as a list and served no entries;
    it now serves every open entry, marked too long where it is.
  - Search hits list `key` and `snippet` as tainted.
  - Tests `v1b2_caps_tests` (3); mutations C1–C13 in `docs/qa/mutate-072b2-slice2.py`.
- **As built (sixth session): `/state` and `/snapshot`.** `v1_routes::cap_embedded` runs on
  v1's copy of each body before `tagged`. Lists: `/state` `threads` (200), `queue.pending`
  and `queue.decided` (100), `needs.open`, `.snoozed`, `.done_today` (100 each), `lines`
  (50), `schedules`; the snapshot's `pending` (100), `needs_you.open` (100), `lines` (50),
  `schedules`, `today.reservations`. Each keeps its count; every string over 8,000 bytes is
  cut by `clip_fields` (scrubbed first), with `fields_clipped: true` on the entry (or on the
  body for a field outside the lists). Then, while the body as served (marked, scrubbed) is
  over `RESPONSE_CAP` less `ENVELOPE_RESERVE` (an upper-bound estimate: each entry as
  served plus a comma, the rest of the body, room for every flag), the largest list (by
  bytes) loses its last entry; `tagged`'s cap check stays the last guard. A cut list says
  `"<key>_more": true` in the object holding it (`queue.pending_more`). The snapshot keeps
  the legacy feed's `rev` (over the whole snapshot, which is always capped the same way).
  `/state`'s thread rows and orchestrator row are now `served_row`s (the task list clipped
  by `v1_plan`; they carried the raw list before). Something with nothing to page (the
  snapshot's `ledger` over thousands of agent-written line names) still answers
  `500 response_too_large`. Test `state_and_snapshot_cap_their_lists`; mutations D1–D8.
- **As built (seventh session): queue `too_large`.** One rule,
  `v1b_app::queue_item_too_large`: the stored item as JSON is over `PHONE_HASHED_MAX`
  (512 KiB). `GET …/queue` and `GET …/queue/{item}` mark such an item `too_large: true` and
  clip its strings over 8,000 bytes (scrubbed first, `fields_clipped: true`); `decide`, each
  item of a `batch`, `revise` and `done` on it answer `409 too_long_for_phone` (a check-11
  refusal: nothing runs, the nonce isn't used). The list and the intents measure the same
  stored item, so they always agree. `/state`'s `queue.pending` doesn't say `too_large`
  (its entries are clipped and say `fields_clipped`; the phone fetches the item route
  before a card). Test `an_oversized_queue_item_is_too_large_and_refuses_every_intent`;
  mutations Q1–Q5.

#### Origin and taint on every message (external review C11)

Every entry in `messages?` and every `message_created` carries:
- `origin` ∈ `you` (the window, or a phone-signed `chat` or `chat_op`),
  `client:<fp>` ("via"), `agent` (a thread's or orchestrator's own output, tool results
  included), `system` (the app's fixed notices), `buyer` (text the app received from a
  buyer and stored as such), `xws:<workspace>` (another workspace's agent);
- `tainted`: `false` only for `you` and `system`, `true` for everything else.

**As built** (`events::origin_of`, worked out from the stored `kind` and `sender`, never
from a stored `origin`; anything not recognised is `agent`, so it fails closed): a `user`
message from `you` is `you`; `client:<fp>` stays as it is; `xws:<workspace>/<session>` is
served as `xws:<workspace>`; every other sender (`app`, `threads`, `orchestrator`,
`handoff`, `handoff-resume`, `schedule`, `setup`) is `agent`. Every other kind (`text`,
`tool_use`, `tool_result`, `result`, `xws_result`, `plan`, media, …) is `agent`. A
`notice` is `system` **only** when its text is one of the app's fixed texts
(`events::NOTICE_*`: "stopped", "new conversation", "reopened: it has new work", "won't
continue by itself after the usage limit resets", "interrupted: the app closed in the
middle of this turn"); a notice with variable text (`📌 Added to Needs you: …`, `failed:
…`, resolve notes) can embed agent text, so it's `agent`. Nothing stores buyer text as such
yet, so `buyer` doesn't appear.
**Fixed (review-072s2a MED 2, sixth session):** two senders made `you` without the user
typing it. `tell_agent` (the app's note to a thread when a Needs you entry is answered,
dismissed, done or stuck, and a setting revert) sent as `you`, quoting agent text (titles,
step and question text); it now sends as `app-note` (`events::SENDER_APP_NOTE`), still
`paused_ok` (it follows the user's own action), and the window labels it "from the app".
Imported Claude Code user turns (an agent can trigger an import, and the session file is
agent-writable) are `imported` (`SENDER_IMPORTED`). Both are `agent`. The only "you"
senders left are the window's sends (main.rs IPC, `submit_orchestrator`), the phone-signed
chat (`v1_send_you`) and an edit keeping its message's sender; the source scan
`every_you_in_the_code_is_listed` fails on any new `"you"` in the code until it's listed
with a reason. Test `app_notes_and_imported_turns_are_never_you`; mutations Y1–Y4.
**Fixed (review-072b2-s2b MED 1):** imports made before 0.7.2b are stored as sender `you`
with `imported: true`. `origin_of` now serves anything with `imported` set (any value but
`false` or null) as `agent`, whatever its kind or sender. Tests: the stored legacy shapes in
`every_message_says_its_origin_and_taint` (messages and `message_created`) and
`app_notes_and_imported_turns_are_never_you`; mutations F1, F1b.

Every other v1 body keeps the per-field `"tainted": [...]` list, and `docs/phone-client-protocol.md`
§10 lists every field across all bodies that can carry agent- or buyer-written text.
*(As found in slice 2: no v1 body has such a list yet. The user's decision, 2026-11-29, as
relayed: "if the design says v1 bodies carry per-object "tainted": [...] lists, build them
in slice 2", with a test that an agent-written field is marked.)* **As built**
(`api::taint`): the router runs `taint::mark` once over every v1 JSON body (request auth,
intents, and the ETag'd `/state` and `/snapshot` before their `rev`) and every event's data.
Each object gets `"tainted": [<field>, …]` listing its fields named in
`taint::TAINTED_FIELDS` (the §10 list by the names the bodies use, plus `thread` where an
object names a thread and a queue item's `file`, which is made from its line and summary)
whose value is text, a number or a list of those. It goes by name and fails closed: a
workspace's `name` or the user's own queued `text` is listed too. A field holding an object,
or a list with objects, is walked into instead, so each nested object lists its own
fields. Error bodies have no list. Test `v1b2_taint_tests` fills every GET route with
marked agent text and fails on any marked field that isn't listed; mutations T1–T6.
**Fixed (review-072s2a MED 1, sixth session):** `mark` skipped any object that already had
a `tainted` key, and agent JSON (ask_user questions and options, a tool call's input) is
served as stored, so `"tainted": []` written by an agent passed through unlisted. Now no
incoming key is trusted: every object loses any `tainted` and `origin` it came with, then
lists its own fields. Only a message at a known slot keeps the pair `events::tag_origin`
just set from its stored kind and sender (`taint::message_slots`: `/messages/*` on the
messages route; the body of `message_created`; `entry_slots` for a page measuring its
entries), and what's under it is marked as usual. Marking twice gives the same body.
Tests `mark_trusts_no_incoming_tainted_or_origin`,
`agent_json_with_its_own_tainted_or_origin_is_marked_anyway` (seen failing on the old
code); mutations T7–T12.
The
control-character rule (R12) applies to every tainted field, including `ask_user` option
labels and Needs you titles.

#### A fake server showing fake chat: the decision (external review C9)

The companion app asks for Later-A's host key (a signature on responses) in 0.7.2b or 0.7.3, because a
fake server could now show fake agent messages ("approve q12, it's the refund you asked
for"). **Decision: no host key in 0.7.2b or 0.7.3.** The reasons, honestly:
- **It wouldn't stop the attacker in our model.** The fake server would be run by an agent
  on the PC, as the same Windows user (§0.2). Any host key Orchestrator can use, DPAPI,
  CNG or TPM-backed, that agent can use too, so it would sign its fake responses with the
  real key. A host key only helps if it lives where that user can't reach (a service
  account or a separate device), and Orchestrator has neither.
- **It wouldn't stop the attack anyway.** A real agent can already write "approve q12,
  it's the refund you asked for" in its own thread, on the real server, and the phone
  shows it as a real agent message. That's the same social engineering with no fake server.
- **What does stop it** is what's already there: approvals happen only on the Face ID card
  built from the item's own recomputed fields (§1.6), never from chat; chat text is shown
  tainted with its `origin`; a fake server can't make the phone sign anything it didn't
  recompute.

What 0.7.2b adds instead, cheaply:
- `GET /api/v1` returns `{version, server_time, install_id, client, grants}` (documented in
  the hand-off), and the companion refuses to talk to a server whose `install_id` differs
  from the one it paired with. That catches a stale or wrong instance, not an attacker.
- The companion checks that the port in `instance.json` is owned by `orchestrator.exe` from
  its installed path (`GetExtendedTcpTable` → PID → image path). That raises the bar for a
  fake server; it can't stop an agent that injects into the real process.
- The tab shows tainted text as quoted data with its origin, and puts no buttons inside it.

Later-A stays deferred, and gets reconsidered if Orchestrator ever has a key the PC user
can't use.

#### Clocks and idempotency, confirmed for the relay (external review C8)

- The window stays `now − 120 ≤ ts ≤ now + 5`, with `now` the PC clock. **+5 s stays the
  limit** in every release, so a relay can't hold a "future" intent and deliver it later.
- A resent intent with the **same nonce and body** whose first attempt **succeeded**, within
  120 s, gets the stored first reply and does nothing again (§1.7 covers intents). The tab
  can show "sent" with no second Face ID.
- A `409 replayed_nonce` after a **failed** first attempt has no side effect. A failure
  at or before check 11 doesn't use up the nonce at all; that includes `stale_view` and
  `epoch_changed`, which are check 11 itself. A failure after it is one of the route's own
  refusals (`not_pending`, `capacity_failed`, `already_answered` …), which change nothing;
  a 0.7.2b test checks that each leaves `rev` and the audit log unchanged.
- A reconnect burst of about 10 `messages?after=` reads fits the read burst of 60.
- the companion app's own rules (never queue an intent; `exp = ts + 110` dropped at every hop; refuse to
  sign when the PC offset is over 30 s) are compatible and recommended.

#### Documented limits and charsets (for the companion app)

One table goes into `orchestrator-api.md` (and is in `docs/phone-client-protocol.md` §7): the
request body cap per route (none for GET and DELETE, 64 KiB JSON by default, 32 MiB manual
files, 35 MiB inbox and media upload), the 768 KiB response cap and `max_bytes`, message text
(256 KiB served whole), event text (8,000 bytes per field), attachments (10 per message),
thumbnails (512 px JPEG), media ranges (768 KiB), the inbox and upload caps, rate limits,
stream limits and nonce cache sizes, and the charset of every id in a path or query
(workspace id, thread name and the `orchestrator` alias, `mid`, `turn_id`, item, need,
question, media and upload ids, attachment names, `cursor`, `thread_epoch`, `rev`). **Every
id the server makes is from `[A-Za-z0-9_.-]`**, so none contains `/`, `?`, `%`, `\0`, CR or
LF and none needs percent-encoding; attachment names that could hold other characters are
percent-encoded by the client, and the signed target is the bytes as sent (§1.5). A test
asserts the table against the constants in code and checks every id the server makes.
**As built (slice 2, seventh session):** `v1b2_limits_tests` checks each number in
phone-client-protocol §7 against its constant (the units are exact: "25 MB" was 25 MiB in code, so
the table now says MiB; "one event ≤ 64 KiB" had nothing behind it and was taken out), the
sums that keep a
whole entry under `RESPONSE_CAP` (`PHONE_HASHED_MAX` + `ENVELOPE_RESERVE` + 64 KiB for
`tainted` lists and served extras; a text piece; a clipped message; a range; an upload's
base64 within its body cap), and every id on the GET routes against the charset. **One
exception, the orchestrator's decision (2026-11-29, as relayed):** a Needs you entry for a
queue item is `queue:<item id>` or `manual:<item id>` (released in 0.7.1; renaming would
change released ids), so `:` is allowed in those two need-id forms only; plain and `%3A`
reach the same entry. The scan also found PC paths in v1 bodies: see "No filesystem paths
in v1 bodies".
**Event size, as built (review-072b2-s2b MED 3):** the stream had clipped nothing, so
`item_created` carried the whole queue item (probe RP4: a 900 KiB payload gave a
922,211-byte event). Now every event goes through `v1_events::frame`: an `item_created`
item too large for the phone (`queue_item_too_large` on the stored item, or the event's copy
over `PHONE_HASHED_MAX` when the store no longer has it) is marked `too_large` with its
strings clipped, as in the list; every string over 8,000 bytes at any depth is scrubbed and
cut by `clip_cut`, with `fields_clipped: true` on the event; then the tainted lists and v1's
redaction. An event whose `data` is still over `EVENT_MAX` (= `RESPONSE_CAP`, 768 KiB) is
replaced by `resync` and a log line, never sent cut short. Test `no_event_is_over_its_bound`
(real `queue_add` items over real TCP); mutations F3a–F3d. **0.7.3:** the legacy business
feed (`/api/business/{ws}/events`) sent whole hub lines; it now goes through the same
`v1_events::bound` and `over_cap` (no taint lists or path changes there: its shapes stay
the legacy ones). Test `the_legacy_feed_has_v1s_event_size_bound`.

#### No filesystem paths in v1 bodies (slice 2, seventh session)

**The orchestrator's decision (2026-11-29, as relayed):** "v1 serves `ws` as the workspace
id everywhere", and no v1 body carries a filesystem path. Found by the limits test:
per-workspace `/needs`, `/state`'s `needs` and `/questions` served `ws` as the workspace's
path, and queue items, Needs you entries, thread rows, messages and `/snapshot` served
`workspace`, `drop_dir`, `cwd`, `path` and attachment paths. **As built**
(`v1_routes::unpath`, on each server-made object, never on agent-written JSON inside it):
`ws` and `workspace` holding a path become the workspace id; `attachments` become file
names (fetch a message's through its media ids, a queue item's through
`attachments/{name}`); `drop_dir`, `cwd` and `path` go (the snapshot's `ws.path` too; its
`rev` stays the legacy feed's). **The one exception, approved:** a queue item's
`attachments` (any object with a `payload_hash`: the queue list and item, `/state`'s queue,
`/snapshot`'s `pending`, a Needs you entry's `queue`) keep their paths, because
`payload_hash` covers them and the phone recomputes it (0.7.2 vectors); 0.7.3 removes the
exception (`hash_v` 4, below). Agent text (a tool call's input, a reply) can still name a path: that's tainted
content, not a server field. Test `no_v1_body_carries_a_filesystem_path` (every GET route
scanned for `X:\`, `X:/`, a leading `\\`, `:\` or a leading `/`, allowing exactly that exception,
plus the twin: a queue item still serves its path); mutations PA1–PA7.
**Fixed (review-072b2-s2b MED 2):** both thread-create replies (`POST …/threads` by request
auth and chat_op `thread_create`) served the raw row, with `cwd` and `workspace` as paths;
both now go through `served_row`, as the GET routes do. Test
`no_write_or_intent_reply_carries_a_filesystem_path` makes each write that answers with an
object for real (thread create and send by request auth; thread create, chat, handoff,
decide, revise, done and inbox by intent) and scans every reply; mutations F2a, F2b.

#### `instance.json`: no more in-place fallback (design only)

Today `config::write_atomic` writes a temp file and renames it, retrying 10 × 50 ms; if a
reader still holds the file open, it **writes in place** (`src/main.rs:796` logs this). A
reader that opens it without `FILE_SHARE_DELETE` (Python's `open()` on Windows) blocks the
rename, and an in-place write can show it half a file.

- **Fix:** never write in place. Retry the rename (`MoveFileExW` with
  `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`) with backoff from 50 ms to 1 s for
  up to 10 s, on a background thread so startup doesn't wait. If it still fails, keep the
  old file whole, log it, raise one Needs you heads-up ("instance.json is held open by
  another program"), and retry every 30 s until it succeeds. Every caller of `write_atomic`
  gets the same behaviour.
- **Readers** (the companion) already re-read on bad JSON (business-tab B2). They also
  re-read after 1 s on a refused connection or `401`, since the old file can name the last
  run's port and token.
- **Tests:** a reader holding the file for 300 ms: the write lands by rename after it lets
  go; a reader parsing in a loop 1,000 times never sees invalid JSON; a reader holding past
  the budget: the call reports busy, the old content is intact, and no temp file is left.
  **Mutations:** putting the in-place fallback back fails the "old content intact" test;
  cutting the retries to one fails the 300 ms test.
- **As built:** `config::write_atomic` (budget `ATOMIC_BUDGET`, 10 s, a parameter so tests
  can shorten it) returns `Ok(true)` when
  the text landed and `Ok(false)` when the file was still held (old file whole, temp file
  removed); it never writes in place. `config::Landing::write_until_landed` retries every
  30 s and calls its busy hook once; main.rs runs it on its own thread, and the hook logs
  and raises the Needs you heads-up. Quit deletes the file through the same `Landing`
  (`INSTANCE_FILE.remove`): each try holds its lock and checks whether quit ran, so a
  rename can't land after the delete (review-072s2a LOW, sixth session: it could, leaving
  the last run's port and token on disk). Test `no_write_lands_after_quit_removed_the_file`;
  mutations L1–L2. A reader opening the file in the instant of a rename
  gets a sharing violation (error 32) and should retry, as the companion already does on bad
  JSON. Tests `config::atomic_tests` (4), mutations I1–I5 in
  `docs/qa/mutate-072b2-slice2.py`.

#### Probing client ids: one 401 (external red-team review)

The red team found that a caller without any key could tell a revoked client from a live
one (`401 revoked_client` came before the signature), and an unknown id from a known one
(`unknown_client` against `bad_signature`). **The orchestrator's decision (2026-11-29, as
relayed):** "Use ONE code. Unknown id, unverified client, revoked client with a bad
signature, and a bad signature all get `401 bad_signature` with one fixed message, so the
bodies are byte-identical apart from request_id. revoked_client and stale_ts are returned
ONLY after a valid signature. Keep the unknown-id rate bucket, and make sure a revoked id
can't be used to dodge it."

**As built** (`Guard::refuse_sig`, `Guard::after_sig`, `auth::SIG_REFUSED`):
- Request auth: the precheck (before the body) refuses an unknown or unverified id with
  the one `bad_signature`; a revoked or live client goes on to the signature. After a valid
  one: revoked (`revoked_client`), then the ts window and start + 1 s (`stale_ts`), then
  the rate limit and the nonce.
- Intents: the kind check needs the header only, so it comes before the id is looked up
  and keeps its message. An unknown or unverified id and a client without a `sign_key`
  get the one `bad_signature`. After a valid signature: revoked, the native Allow (C3,
  message unchanged), then `stale_ts`. On the two two-kind routes a header kind that isn't
  the one the body or entry picks also gets the fixed refusal (it's told before the
  signature).
- Every `bad_signature` from these paths, and every revoked client's request, draws from
  the unknown-id bucket, so once it's empty they all carry the same `Retry-After`; a valid
  request from a live client never waits on it. A revoked client's bad signatures don't
  make it `suspect` (no heads-up for a client that's gone).
- **Still told before the signature, for a known id** (§1.6 steps 6–7 and the body, as in
  0.7.2): on an intent route the body's format (`400`), the grant (`404 no_workspace`,
  `403 missing_scope`) and the decisions switch (`403 decisions_off`); on request auth a
  body over the route's cap (`400`). Each still tells a keyless caller that an id exists
  (not whether it's revoked). The time to upload a body differs too (an unknown id is
  refused before it). Not changed here: see the 0.7.2b handoff's open items.
  **0.7.3: an accepted residual** (review-log-api "Probe distinguishing revoked from
  unknown"; the orchestrator's decision, 2026-12-02): no code change in 0.7.3. The fix,
  a candidate for a later release, is to move §1.6's pre-signature checks (body format,
  grant, decisions switch, and the request-auth body cap) after the signature, so a
  keyless caller gets the one `bad_signature` for any id. It reorders auth, so it is its
  own Opus-high slice with its own red team.
- Tests `v1b2_probe_tests` (3); mutations R1–R9 in `docs/qa/mutate-072b2-slice2.py`.

#### Build (0.7.2b)

- the decisions switch for every workspace kind (off by default, window-only on);
- `chat_op` (all five ops, with `subject`), `ClientProof<Chat>`, and the `chat_intent_only`
  flag;
- `intent:permission` and permission prompts in `GET …/questions`;
- media ids, fetch with ranges, upload;
- `GET /kill-switch`, `intent:kill_all`, and the body-picks-the-kind rule on
  `PUT /kill-switch`;
- `plan` and `plan_changed`, handoff, `GET …/models` and model choice;
- `turn_delta.part`; `RESPONSE_CAP`, `max_bytes`, the message-text route and the capped
  `/state` and `/snapshot` lists; `origin` and `tainted` on every message; `install_id` in
  `GET /api/v1`;
- the limits table; the `instance.json` fix;
- vectors for `permission`, `kill_all` and `chat_op` (every op), and the resuming-set
  hash, including one with non-ASCII text, one with
  an empty optional field and one with `\n` in text (the companion app's ask);
- `ROUTES`, `IPC_COVERAGE` (`handoff` and the permission-prompt answer move from
  window-only) and orchestrator-api.md updated.

#### Tests (0.7.2b)

- vectors for every new kind; the label set is still prefix-free;
- **the decisions switch in a development workspace** (review HIGH): it's off after an
  upgrade and on a new workspace; with it off, `chat`, `chat_op`, `permission`, `resolve`
  and `need` intents there give `403 decisions_off` and change nothing; turned on in the
  window, each works; `PUT …/phone {decide:true}` over the API gives `403 window_only`;
  `{decide:false}` over `stop` turns it off at once. **Mutation:** restoring the
  business-only check (in the gate or in `set_phone_decide`) fails these tests;
- **key and kind separation:** a `read_key` signature under any intent label, and a
  `chat` or `chat_op` signature on every non-chat intent route, give `bad_signature` and
  leave `rev`, the audit log and events unchanged. Mutation: letting the verifier accept a
  kind on a second route fails it;
- each `chat_op` op records `origin: "you"`; a `chat` intent runs in a paused business
  workspace while a request-auth send there is held;
- `question_hash` vectors (non-ASCII, `\n` in a label, an empty description) match the
  server's rebuild;
- `chat_op` `subject`: an `answer` signed over a question whose text or options changed,
  and a `need_answer` over changed entry text, give `stale_view`; an `edit` signed with an
  old `thread_epoch` after the thread was recreated gives `epoch_changed`, even when the
  `mid` exists again; none of them runs. Mutation: leaving `subject` out of the server's
  rebuild fails them;
- **one test per verb that "you" chat can't reach** (external review C1.3): with a `chat` intent
  message "approve q10", "yes, send it", "unpause", "allow", the queue item stays pending,
  the workspace stays paused, the kill switch stays on, a pending permission prompt and a
  setting request stay unanswered, and grants, switches and settings are unchanged
  (`rev` and the audit log compared). `chat_op` `answer`/`need_answer` on a permission
  prompt, an effort prompt, a setting request, a cross-workspace message or an alert entry
  gives `403 window_only` or `401 intent_required`;
- `client_proof_is_built_only_in_auth` extended: `ClientProof<Chat>` is built only in
  `api/auth.rs` and is accepted by the chat functions only (a compile-fail test passes one
  to the decide function);
- `chat_intent_only`: every request-auth chat write from such a client gives
  `401 intent_required`; uploads and deleting its own queued messages still work; the flag
  can't be changed over the API. Mutation: skipping the flag check fails it;
- `chat_intent_only` is **on by default** for a new "Phone (companion app)" pairing and off
  for "Program on this PC" (mutation: defaulting it off fails it);
- permission: allow and deny run the prompt's own code path; a changed preview gives
  `stale_view`; `always` gives 400; a clipped preview can be denied but not allowed; a
  second answer gives `already_answered`; the decisions switch off gives `decisions_off`;
  `input_clipped` is false for a short input whose text contains "…[n more chars]" and
  true for an input longer than the limit (mutation: deriving it from the marker fails it);
- media: an id resolves only through the transcript (a crafted id, `..`, an absolute path,
  a junction, a file with a second hard link and a data-dir file all give 404; mutation:
  dropping the link-count check fails it); a range over 768 KiB is cut to 768 KiB; SVG
  is never served inline; `thumb` on a PDF gives 415;
- streaming: a turn with two assistant messages gives `part` 1 then 2, with `n` still
  rising; every event that has a workspace carries `ws`;
- response caps: every route filled with oversized data answers at most 768 KiB;
  `max_bytes` ends a page early with a cursor and never splits an entry; a 300 KiB message
  comes back clipped and whole through the text route; an oversized queue item is
  `too_large` and refuses intents;
- origin: each origin appears on the right messages, and `tainted` is false only for `you`
  and `system`;
- `GET /api/v1` carries `install_id`; a replayed intent that succeeded returns the stored
  reply and changes nothing; each post-check-11 refusal leaves `rev` and the audit log
  unchanged;
- upload: over 25 MB gives 413, the daily cap gives 429, a bad name or type gives 400, an
  upload from another client or workspace can't be attached (404);
- kill switch off: a changed resuming set gives `stale_view`; a workspace with decisions
  off ends up paused, not resumed; per-workspace pauses survive; a client without `decide`
  on `"*"` gets `missing_scope`;
- `PUT /kill-switch`: a `kill_all` signature with `{on:true}` and a `control` signature with
  `{on:false}` both give `bad_signature` and change nothing (mutation: accepting either kind
  for either body fails it);
- `plan_changed` carries the list and is clipped; a request-auth handoff in a paused
  business workspace gives `workspace_paused`, and a `chat_op` handoff there runs; an
  unknown model gives 400;
- the limits table matches the code; the `instance.json` tests and mutations above.

**`need_answer` and questions** (review-072b2 MED 2, the orchestrator's decision,
2026-11-29, as relayed). The entry-text hash doesn't bind a question's options,
descriptions or other questions, so a fake server could reword an option the user picks.
An entry that carries `questions` is therefore refused on `POST …/needs/{id}/answer` with
`409 use_questions_route` (a check-11 refusal: nothing runs, the nonce isn't used), and the
phone answers it with `chat_op` `answer` on `POST …/questions/{id}/answer` (the same id),
where `question_hash` binds them. No vectors change. **Open (LOW, for 0.7.3):** 0.7.2's
`need` answer on an *alert* entry that carries questions has the same gap; released
behaviour isn't changed in 0.7.2b.

### 0.7.3: settings, spend and budget from the phone (design)

The user's decision (§9.6): settings, spending and budget can change from the phone, with
Face ID. This **replaces Later-B's confirm design**: there are no window confirms and no
`PATCH /settings`. Each change is one Face ID intent over typed fields the phone shows.

**Scopes and switches.** `settings` and `spend` (§1.2), each needing a `sign_key`, and each
behind its own window-only switch, "Allow settings changes from paired phones" and "Allow
spending changes from paired phones", off by default. Each exists **per workspace**, which
gates that workspace's ops, and **once app-wide**, which gates the app-wide ops (those in
`SETTINGS_V1` marked app-wide, under `PUT /settings/{op}`). `stop` turns any of them off over
the API (`PUT /workspaces/{ws}/phone {settings:false}`/`{spend:false}`, and
`PUT /phone {settings:false}`/`{spend:false}` for the app-wide pair, `stop` on `"*"`). **The
decisions switch doesn't apply** to `setting`, `spend` and `setreq`: they have their own
switches, so turning phone decisions off doesn't stop a settings change, and the lost-phone
procedure turns all three off. No on-PC key can sign these kinds.

**The allowlist.** A committed table, `SETTINGS_V1`, lists every op the API can change, with
its kind, its scope (app-wide or per workspace) and its fixed ordered field list. A test
fails the build if an op or a `settings_user` key is added without a classification. The
default for anything new is window-only.

| Kind | Ops (window op) |
|---|---|
| `setting` | `busy` (`busy_set`), `digests` (`set_digests`), `notify` (`set_notify`), `schedule` add/edit/remove/enable (`schedule`; also needs `chat` in that workspace, below), `lesson_scope` (`set_lesson_scope`), `thread_model` (`configure`: backend, model, effort of a thread or the orchestrator), and the `settings_user` keys the table marks phone-safe |
| `spend` | `budget` (`set_budget`: day, week), `capacity` (`set_capacity`: the gates, fallback, cap), `mix` (`mix`), `line` (`line`: add, edit, remove a line with its money limits) |
| **window only for now** | `notes` (`notes_user`) and `lessons` (`lessons_user`): they're content the agents read as instructions, not settings, and the user's decision covers settings, spend and budget |
| **never** | `permission` (permission level), `xws` (cross-workspace rules), `set_workspace_kind`, the phone switches on, the vault, the API key, CLI and backend paths, anything path- or command-valued, and everything already "window only, always" in §3.8 |

**Field encoding.** Each op's fields are encoded in its fixed order as
`fields_hash = sha256hex(lp(f1) ‖ … ‖ lp(fn))`, with §1.4's encodings plus: money as integer
cents, percentages as integer percent, minutes as integers, and an absent field as the empty
string. **Free text** (a schedule's message, a line's name) is its raw UTF-8 inside `lp()`,
newlines and all: the length prefix makes it unambiguous, and nothing is escaped or
normalised. **A list** is `lp(count)` followed by `lp(element)` for each element in order, so
elements may contain any character; the whole list is then one field, `lp(that encoding)`. `GET /settings/v1` (read on
`"*"`, plus each workspace's ops under `GET /workspaces/{ws}/settings/v1`) returns each op's
current fields; the phone recomputes `fields_hash` from what it shows.

**Intents.** Signed after `label ‖ lp(install_id) ‖ lp(client)`:

| `kind` | Fields |
|---|---|
| `setting` | `lp(ws or "*") lp(op) lp(target) lp(old fields_hash) lp(new fields_hash)` |
| `spend` | the same fields, under its own label |
| `setreq` | `lp(ws) lp(request_id) lp(op) lp(target) lp(old fields_hash) lp(new fields_hash) lp(decision ∈ approve, reject)` |

All end with `lp(ts) lp(nonce)`. `target` is the item an op acts on (a schedule id, a line
id, a thread name) or empty; the server takes a setting request's target from the stored
request, so a signature for one line or schedule can't apply to another even when their
fields hash the same. A `setreq` always signs the route's `ws`, the workspace the request
came from, **also for an app-wide op**; such an answer needs the op's scope on `"*"` and the
app-wide switch. The old hash must equal the current one (`409 stale_view`), and
the server recomputes the new hash from the body's typed fields.

**Routes.**

| Route | Scope | Auth |
|---|---|---|
| `GET /settings/v1` · `GET /workspaces/{ws}/settings/v1` | read (`"*"` for the first) | req |
| `PUT /settings/{op}` `{target?, fields}` (app-wide ops) | settings / spend on `"*"` | intent:setting / intent:spend |
| `PUT /workspaces/{ws}/settings/{op}` `{target?, fields}` | settings / spend | intent:setting / intent:spend |
| `GET /workspaces/{ws}/setting-requests` | read | req |
| `POST /workspaces/{ws}/setting-requests/{id}/answer` `{decision, fields}` | the op's own scope | intent:setreq |
| `PUT /workspaces/{ws}/phone {settings:false}` / `{spend:false}` | stop | req (on: `403 window_only`) |
| `PUT /phone` `{settings?:false, spend?:false}` (the app-wide switches) | stop on `"*"` | req (turning one on: `403 window_only`) |

- The kind must match the op's kind (a `spend` op under `setting` gives `bad_signature`).
- **Schedules reach chat**, since a schedule's message is later sent to a thread. So the
  `schedule` op (and a setting request for it) also needs `chat` in that workspace, the
  schedule's thread must be in that workspace, and the message it sends is recorded
  `origin: "client:<fp>"` ("via"), never "you". Without `chat`: `403 missing_scope`.
- Agents' setting requests (`request_setting_change`, gap 7) can be answered from the phone
  only for allowlisted ops; others stay `403 window_only`. Effort prompts (an agent asking
  to run a thread above the effort cap) stay `403 window_only` in 0.7.3: they are `ask_user`
  questions answered before the thread exists, not a `thread_model` change, so they have no
  `setreq` field list (decided in the build, review-073a LOW 4). Cross-workspace messages
  stay PC-only.
- Every change goes through the window's own function, emits `settings_changed` (to `"*"`
  read clients), and is audited `SETTING <op> by=user via=client:<fp>`.

**Build:** the scopes and switches, `SETTINGS_V1` and its classification test, the three
kinds, the routes, vectors for every kind and op's field list, `IPC_COVERAGE` moving the
listed ops to v1, and orchestrator-api.md.

**Tests:**
- vectors for every op's `fields_hash` and every kind, including a list, free text with
  `\n`, and a `setreq` pair whose two targets have the same `fields_hash` but different
  strings;
- a `setreq` signed for target A, sent for a request whose stored target is B, gives
  `bad_signature` (mutation: dropping `target` from the rebuild fails it);
- app-wide ops need the app-wide switch and `"*"`; a workspace's switch doesn't open them;
  the decisions switch off doesn't block a settings change, and the settings switch off
  does;
- `schedule` without `chat` in that workspace gives `missing_scope`; a schedule naming
  another workspace's thread gives 400; its later message is "via";
- `notes` and `lessons` have no 0.7.3 route;
- `stale_view` when the setting changed after the phone loaded it;
- a `spend` op signed as `setting` gives `bad_signature`; a `chat` or `read_key`
  signature on any 0.7.3 route gives `bad_signature` (mutation: a key fallback fails it);
- each switch off gives `403 settings_off` / `spend_off`; turning one on over the API gives
  `window_only`, including `PUT /phone {settings:true}`;
- `PUT /phone {spend:false}` blocks an app-wide spend op at once (`spend_off`), with no
  restart or reconnect;
- a never-op (`permission`, `xws`, `set_workspace_kind`, the API key) has no route, and a
  setting request for one gives `window_only`;
- an unclassified new `settings_user` key fails the build;
- an app-wide op from a client without `"*"` gives `missing_scope`;
- the result equals the same change made in the window (same state, same audit line,
  same `settings_changed`).

#### No PC paths in queue items (0.7.3; the orchestrator's decision, 2026-11-29, as relayed)

"payload_hash v2 hashes attachment name + sha256 instead of the PC path, then drop paths
from v1." Until then a queue item's `attachments` are the one place a v1 body serves a PC
path (0.7.2b "No filesystem paths in v1 bodies"): the 0.7.2 recipe and vectors hash each
attachment's path. The new `hash_v` gets its own vectors; old items keep their hash.
**As built (0.7.3 slice C):** `hash_v` 4 adds the bytes `v4` after the `v3` part and hashes
each attachment as `part(file name)` + its raw SHA-256 (or `<missing>`) instead of
`part(path)`; `queue_add` makes `hash_v` 4 items, and older items keep their version and
hash (the window still approves them). v1 serves a queue item's `attachments` as names
everywhere (`unpath`, now with no exception; `{name, path, …}` objects lose `path`, which
also fixes `item_created` on the v1 stream). A `hash_v` 2 or 3 item with attachments can't
be recomputed without its paths, so v1 `decide` and `revise` refuse it with
`409 old_hash_version`, as for `hash_v` 1. Vectors 7–9 in `api-vectors.json` →
`payload_hash` are vectors 4–6 at `hash_v` 4. Tests
`hash_v4_covers_attachment_names_and_bytes_not_pc_paths`, `a_v3_hash_never_verifies_as_v4`,
`api_vectors`, `no_v1_body_carries_a_filesystem_path` (exception removed),
`item_created_carries_no_attachment_path`, and the `old_hash_version` cases in
`a_signed_decision_approves_with_the_signed_hash_and_later_changes_void_it`. The legacy
`/api/business/*` feed is unchanged: it still serves `path` (token auth, retiring).

#### QR pairing for phones, and Replace (0.7.3; design in §1.3.1 and §1.3 step 7)

**Why 0.7.3 and not a 0.7.2c slice.** It isn't small: a pre-auth route, a new native window
with capture exclusion, a new dependency (a QR encoder), Replace (designed, never built), and
a red team, because it changes pairing. And nothing could use it sooner: The companion app builds the
tab only once 0.7.3 is done (phone-client-protocol, opening note), so a 0.7.2c would ship code with
no consumer. It doesn't touch 0.7.2b: no label, field, route or vector there changes.

**Build** (Opus **high**: pairing):
- **Q1 Replace** (`src/app/clients_app.rs`, `src/api/clients.rs`): the `replaces` field, the
  pairing view's chooser, the one-write swap at the new client's first authenticated
  request, audit `CLIENT_REPLACED`. For paste and QR alike.
- **Q2 the QR window** (`src/native_qr.rs`, a sibling of `native_allow`; its tests under the
  same hidden-desktop rule): capture exclusion read back before the first paint, painted
  QR and text form, hide on minimise and lock, close rules, `client_enroll_begin {qr:true}`.
  The encoder: a QR crate with no image features (the companion app uses `qrcode` 0.14, MIT/Apache);
  the builder runs the §12.8 checklist (licence file, current release, pinned version).
- **Q3 the route** (`POST` and `GET /api/v1/pairing` in `src/api/v1_routes.rs`, the
  pairing state in `clients_app.rs`): hold, resend by the three values, burn, uniform
  `410`, the 2-slot verify cap with `503` and the failure heads-up (no rate limit on good
  bundles), the exact method-and-path no-auth match after Host and Origin, credentials
  refused; paste and QR kept apart; `qr:true` refused for a program on this PC; "every QR
  enrolment needs a `HardwareAllow`"; the native Allow dialog's text gains scopes and
  "Replaces", and its `HardwareAllow` carries the Replace target. New error codes
  `409 offer_contested`, `410 offer_gone` and `503 busy` join the §2 registry in 0.7.3.
- **Vectors:** none new for the bundle (unchanged). `api-vectors.json` gains a `qr_line`
  section: valid lines, the manual-code normalisation cases, and lines the regex refuses
  (lower case, 9 and 11 characters, `I`/`L`/`O`/`U`, a trailing `\n`, 65 characters).
- **Docs:** `orchestrator-api.md`: the route, its answers and "grants nothing", and
  **rewrite its 0.7.2 Allow text for the typed fingerprint** (it still describes Allow as
  a click or key press) and for QR pairing (review-qr LOW 8; the file is in another
  workspace, so its owner makes the change from this note). CHANGELOG, phone-client-protocol §2
  (frozen for 0.7.3, §13).

**Red team** (fresh Opus high, before release; §13): a leaked code (post first, post after,
post a same-`read_key` bundle, post an altered-signature copy of the real one), swapping
the held bundle (route, paste, IPC), reading the code (each capture path in §1.3.1,
`WM_GETTEXT`, UIA, the audit, the log, events), the `410` answers telling cases apart,
keeping the real companion out by flooding the route, reaching the no-auth branch with
another method or spelling, Replace aimed at the wrong client or switched after the dialog
opened, and getting any QR client enrolled without the typed fingerprint.

**Done when:** the §1.3.1 tests and mutations pass (L1); the window, run on a hidden
desktop in the scratch instance, paints the code only with the affinity read back, and a
screenshot of it is black (L2/L3, on this PC); the route, driven by the reference Python
signer against the scratch instance, holds, burns and enrols through a `HardwareAllow`
stand-in (L3). L4 is the user pairing the real phone (companion app), with Replace, once
the companion app's half exists.

### Retiring the legacy routes (decided, §9.10; release set by the companion app's move)

The user dropped the legacy business key and `biz.decide`: `orch_sign_key` is the only
Orchestrator signing key on the phone. The legacy `/api/business/*` routes stay until the companion app
has moved, then go.

1. **Now until the companion app moves:** `/api/business/*` keeps working byte for byte: the token, the
   `legacy-prefix|…` strings, bodies, errors, events, the snapshot and its nonce store
   (§5.2). No new feature goes there. `orchestrator-api.md` marks the signed legacy routes
   (`decide`, `revise`, signed `pause`, `unpause`, `manual/…/done`) and the legacy phone
   enrolment **deprecated**, and points to v1.
2. **The trigger:** the companion app's `the companion app's status note` says the tab uses v1 only (its T11) and no
   the companion app build still calls `/api/business`. The orchestrator confirms that with the companion app, then
   schedules the removal in the next release. The user has already said yes to removing
   them at that point.
3. **The removal release** deletes: the signed legacy routes and their handlers; the legacy
   read feed (`GET /api/business`, `…/snapshot`, `…/events`, `…/attachment/…`, unsigned
   `pause`), since the companion app was its only reader; the legacy phone enrolment ops
   (`phone_enroll_*`, `phone_revoke`) and stored legacy keys; the legacy nonce store; and the
   `legacy` vectors (kept in git history). The shared token then gates only the internal
   `/api/*` routes.
4. **Tests in that release:** every former `/api/business` path answers 404 with no side
   effect; `IPC_COVERAGE` has no legacy op; the `v1_refuses_agent_credentials` harness and the
   v1 tests pass unchanged; a legacy phone's key verifies nowhere. The
   `business_feed_routes_are_read_only` test goes with the routes it guarded.
5. **Before it:** any user still on a legacy phone pairing sees a Clients-pane notice to pair
   as a companion-app phone v1, from the release before the removal.

### Later (each needs a go-ahead; not scheduled)

- **Later-A: the session channel and its QR pairing** (C4). Only if the phone needs an
  end-to-end session with Orchestrator rather than the companion app gateway. (QR pairing **through
  the companion app**, which needs none of this, is in 0.7.3: §1.3.1.) It would take,
  already decided:
  - a long-lived TPM/CNG host key (cite design 17 §5.2, Remote: R15), with a host
    signature on every response, which closes B2 for reads too;
  - the QR offer delivered to the capture-excluded window by `evaluate_script` only, never
    on the hub, a log or state.json, with no text form until a click, plus a test (B3);
  - the WIRE §3.2 binding rules: the first valid-MAC key binds even if its proof fails, and
    a pending offer can be burned until `exp` + 120 s (N8);
  - session auth by a no-prompt read key, which is **Orchestrator's own, not the companion app's PSK**
    model (R16);
  - fixed labels such as `orch/v1 client-mac\0` (N1);
  - a single writer task per GCM direction, with a concurrent-send test (R6).
- **Later-B: spend, settings and admin.** *Superseded for settings and spend by 0.7.3*
  (Face ID intents, no confirms, no `PATCH /settings`). Admin stays window-only. The
  original notes, kept for the record:
  - Phone intents only, or a window confirm.
  - Confirms only from the window or a phone client (S3).
  - At the moment of confirming, the phone signs a **fresh** intent over typed fields it
    renders itself (client, method, route, path params, body hash), bound to `confirm_id`
    and a fresh server challenge (R3). `seen` is checked again when it runs.
  - `PATCH /settings` always needs a confirm (S16).
  - Busy mode needs a phone intent.
- **Cut, not planned** (C2, C5, C7):
  - webhooks (if they ever come back, apply S11's limits);
  - the Python and TypeScript SDKs, the CLI, and the OpenAPI generator;
  - `RateLimit-*` headers;
  - transcripts, read markers and resumable uploads (C6). (Tool-prompt answers are no
    longer cut: 0.7.2b answers permission prompts with Face ID.)

## 9. The user's decisions (2026-11-29)

1. Off the PC: **as a companion-app phone only.** Tailscale is being retired and is dropped.
2. A non-Hello PC client **may chat as the user**, with a warning at pairing. Such messages
   are recorded "via client" without "you" privileges; a phone-signed message has them
   (§1.2).
3. The phone app: **design-only, inside the companion app** (§7).

Later the same day, on the iPhone plan (§6 of a private planning doc, not in repo):

4. **The Orchestrator phone client is a tab inside the companion iOS app.** The companion app's threads
   build it, and the companion app's transport and pairing carry it.
5. **Phone chat counts as the user** through a chat-only phone key that works while the
   phone is unlocked, with no Face ID per message. Approvals and other risky actions still
   need Face ID.
6. **Full parity, in steps.** 0.7.2b covers the phone gaps: permission prompts answered
   with Face ID ("Always allow" stays PC-only), fetching agents' media, uploading a file to
   a thread, turning the kill switch off with Face ID, handoff, model choice for a new
   thread, thread task lists in the API, documented size limits and charsets for the companion app,
   and a fix for the `instance.json` non-atomic fallback (designed only). 0.7.3 covers
   settings, spend and budget from the phone with Face ID.

The user's decisions for the Orchestrator tab (2026-11-29, relayed by the companion app):

7. **One Face ID per tab session.** Face ID unlocks the Orchestrator tab, and after that
   approvals, resume and settings need no more prompts. The tab locks when the user leaves
   the app and after 15 min idle. The API must not assume one Face ID per intent; each
   intent is still signed with `orch_sign_key` and has its own nonce and ts.
   *Clarified the same day (the orchestrator, for the user):* "leaves" means leaving the
   **tab** (to another the companion app tab or out of the app), and "idle" means 15 minutes with no user
   input.
8. **Chat to a paused workspace needs Face ID,** and that counts as satisfied while the tab
   is unlocked.
9. **Orchestrator chat history on the phone is kept in memory only.**
10. **The legacy business key and `biz.decide` are dropped.** `orch_sign_key` is the only
    Orchestrator signing key. The legacy `/api/business` signed routes keep working until
    the companion app switches over, then are removed in a later release.

11. **The chat-only key is dropped** (decided by the user, 2026-11-29). With decision 7 it
    adds risk and no benefit inside the tab; this supersedes decision 5 (§8 0.7.2b).
12. **The session cap is 30 minutes** (the user's decision, 2026-11-29). After 30 minutes
    of continuous use, Face ID is asked again.
13. **The Orchestrator tab pairs with a QR code** (2026-11-29, as relayed): "like the companion app
    does". Designed in §1.3.1 for 0.7.3 (proposed); the typed-fingerprint native Allow stays
    the authority step.

## Appendix A. How each review item was handled

| ID | Handled | How |
|---|---|---|
| B1 | fixed, in part rejected | The user decided that on-PC clients may hold `chat` (§9). The risk B1 names is closed another way: unsigned messages and answers are "via client", without "you" privileges, so they can't run while paused (§1.2). `resolve` needs a phone intent. HMAC clients no longer exist. The rejected part is B1's "on-PC can't hold chat", overruled by the user. |
| B2 | fixed | Phones sign only values they recomputed from typed fields, including `payload_hash` (§1.6), so a fake server can't phish a usable signature. A host-signed response comes with Later-A. |
| B3 | fixed | The pairing challenge goes straight to the pairing view, never on the hub, logs or state.json, with a test. QR and `c` are deferred with the same rule written in (Later-A). |
| B4 | fixed | The intent is the request's authentication (§1.6). The companion app topology is in §5.1: The companion app desktop's `read_key` plus the phone's fresh `sign_key`. |
| B5 | fixed | Paste pairing only in 0.7.x. QR and the host key move to Later-A. *(Revised 2026-11-29: QR pairing as a companion-app phone, with no listener and no host key, comes in 0.7.3, §1.3.1; the B3 rule holds for it: the challenge stays out of the hub, logs and state.json, and out of the webview too.)* |
| B6 | fixed (cut) | Secret/HMAC clients are removed (§1.1). |
| S1 | fixed | Suspect, never locked; a valid proof passes; no per-IP limits (§1.7). |
| S2 | fixed | Every on-PC key is treated as agent-usable (§0); `decide` needs a phone. |
| S3 | fixed (cut) | No confirms in 0.7.x. Later-B allows them only from the window or a phone. |
| S4 | fixed | Grants per workspace; the decisions switch gates v1 (§1.2). |
| S5 | fixed | The `status` scope, implied by all (§1.2). |
| S6 | fixed | Alert entries need an intent. `revise` and `inbox` are intents. The revision's hash and origin rule (§1.6). |
| S7 | fixed | Unsigned gives `by: "client"`, signed gives `"user"`, and the push rate limit is kept (§3.6). |
| S8 | fixed | The kill switch only touches granted workspaces (§3.6). |
| S9 | fixed | Events with no workspace go to `"*"` only; the announcement is `{name, fp}` to all; redaction on read; no log (§3.9). |
| S10 | fixed | The busy use case is dropped; busy mode is window-only. |
| S11 | cut | Webhooks are cut (C2); S11's limits are noted for any return. |
| S12 | fixed | Idempotency within 120 s; legacy keeps `replayed_nonce` (§1.7). |
| S13 | fixed | Encodings, raw target and per-kind field lists are specified (§1.4–1.6); one nonce (B4). |
| S14 | fixed | The user names the client in the window. |
| S15 | fixed | A native Win32 Allow dialog with `GetCurrentInputMessageSource` (§1.3). |
| S16 | fixed (deferred) | `PATCH /settings` isn't in v1; Later-B always confirms. |
| S17 | fixed | Only implemented scopes can be ticked. |
| S18 | fixed | All the listed tests are in 0.7.1 and 0.7.2. |
| N1 | fixed (deferred) | The session MAC label is `orch/v1 client-mac\0` in Later-A. |
| N2 | fixed | `install_id` is in every string (§1.4). |
| N3 | fixed | Any `Origin` is refused; no browser SDK. |
| N4 | fixed | `/search` is always filtered. |
| N5 | fixed | Uploads are cut; inbox caps are 25 MB per file and 100 MB per client per day. |
| N6 | cut | No confirms in 0.7.x. |
| N7 | fixed | Paste pairing has a 10-minute challenge and a fresh key (§1.3). |
| N8 | fixed | Citations corrected (§0.1); the WIRE §3.2 rules are written into Later-A; the lockout now matches R1. |
| N9 | fixed | `resolve` is a phone intent; the sub-ops are noted (§3.8). |
| R1 | fixed | Resume by `mid` and `turn_id`, snapshots with `rev`, `(turn_id, n)` deltas; the log is removed; the outbox note is in §4. |
| R2 | fixed | A key per domain; the legacy key stays legacy-only; `read_key` ≠ `sign_key`; fixed labels with no variables. |
| R3 | fixed | `now − 120 ≤ ts ≤ now + 5`, marked used before running; no confirms; Later-B confirms re-sign typed fields with a challenge. |
| R4 | fixed | `ConstantTimeEq` everywhere (§1.4), and the legacy compares are checked in 0.7.0. |
| R5 | fixed | When full, refuse rather than evict. Hello nonces (Later-A) get a 15-minute TTL. |
| R6 | fixed (deferred) | The single-writer rule and its test are in Later-A. |
| R7 | fixed | `X-Forwarded-For` is ignored; no per-IP lockout. |
| R8 | fixed | `deny_unknown_fields` on every body; strict header parsing with a charset per field. |
| R9 | fixed | The announcement ignores busy mode, digests and rate limits. |
| R10 | fixed | `MCP_TOOL_ALLOWLIST` equality test. |
| R11 | fixed | Fixed push texts; the fake notifier; no real push or real the companion app in tests. |
| R12 | fixed | Control characters rendered visibly; hashes over raw bytes (§3.9). |
| R13 | fixed | One shared `docs/api-vectors.json`. |
| R14 | fixed | Tailscale removed everywhere. |
| R15 | fixed | The host key cites Remote (design 17 §5.2); `hk` cites qr-pair-hubkey.md. |
| R16 | fixed | Session auth is labelled Orchestrator's own. |
| R17 | fixed | `client_revoked` tells the relay to drop its state (§1.3). |
| C1 | adopted | No durable log or global seq. |
| C2 | adopted | Webhooks cut. |
| C3 | adopted | No Hello store or `key_store`; Hello Allow replaced by the native dialog plus a phone key. |
| C4 | adopted | QR, host key, session and off-PC are Later-A; off-PC goes as a companion-app phone. |
| C5 | adopted | Only a reference signer and the vectors. |
| C6 | adopted | Admin and rare routes stay window-only; self-revoke is kept. |
| C7 | adopted | 429 with `Retry-After` only. |
| N3 (0.7.1 build) | changed | `orch_reset` keeps the transcript, so it doesn't restart `mid`s or change `thread_epoch`. The epoch changes only when a transcript is deleted and made again; it hashes the first line, which carries a random `epoch_seed` (§4). |

**Revision 3: the iPhone plan's gaps** (§3 of a private planning doc, not in repo; IDs `PH` are new and
separate from the review's):

| ID | Handled | How |
|---|---|---|
| PH1 (gap 1) | designed, then simplified | First designed as a chat-only `chat_key` (decision 5). With one Face ID per tab session (decision 7), "you" chat is signed by `orch_sign_key` inside the session: a 0.7.2 `chat` intent for sends and the new `chat_op` kind for edit, answer, Needs you answer, new thread and handoff. The chat key, v2 bundle and its labels are dropped (decided by the user, §9.11). |
| PH2 (gap 2) | designed, 0.7.2b | `intent:permission` with Face ID over the prompt, tool, preview hash and choice. "Always allow" stays PC-only; a clipped preview can only be denied. |
| PH3 (gap 3) | designed, 0.7.2b | Media ids from the transcript, `GET …/media/{id}` with thumbnails and 768 KiB ranges; no client paths, symlinks or multi-link files; SVG never inline. |
| PH4 (gap 4) | designed, 0.7.2b | `POST …/threads/{t}/media` (25 MB a file, 200 MB a day), ids usable as attachments. Moved from 0.7.3 to 0.7.2b by the user's decision. Resumable uploads stay cut. |
| PH5 (gap 5) | designed, 0.7.2b | `plan` on the thread plus `plan_changed`; handoff route; model choice from `GET …/models`. Moved from 0.7.3 to 0.7.2b by the user's decision. |
| PH6 (gap 6) | designed, 0.7.2b | `intent:kill_all` clears `outbound_paused_all`, signs the exact set that resumes, and pauses first any workspace with decisions off. Revises S2. |
| PH7 (gap 7) | designed, 0.7.3 | Setting requests answered by `intent:setreq` for allowlisted ops only; cross-workspace messages stay PC-only. |
| PH8 (§3.1 limits) | designed, 0.7.2b | One limits and charsets table in orchestrator-api.md and `docs/phone-client-protocol.md`, tested against the code. |
| PH9 (§3.1 `instance.json`) | designed, 0.7.2b | No in-place fallback: longer rename retries on a background thread, the old file kept whole, a heads-up, readers re-read; tests and mutations listed. |
| PH10 (Later-B) | superseded | 0.7.3 makes settings and spend Face ID intents over typed field hashes, with an allowlist and "never" list; no confirms, no `PATCH /settings`. |
| S2 (revisited) | changed | The app-wide kill switch can now go off, but only by a `"*"` `decide` intent naming the exact workspaces that resume (PH6). |
| C6 (revisited) | changed | `settings` and `spend` exist from 0.7.3 (phone intents only); `admin` still never. Tool-prompt answers are no longer cut. |

**the companion app's review** (`an external review`, 2026-11-29; IDs
are the companion app's, prefixed `AT-`):

| ID | Handled | How |
|---|---|---|
| AT-C1 | fixed in design, 0.7.2b | "You" adds exactly two things (runs while paused; read as the user's words). Running while paused needs a phone signature, which the tab session's Face ID backs (decision 8). `ClientProof<Chat>` reaches only the chat functions, a `chat`/`chat_op` signature verifies on no other route, no text is ever an approval, answers are filtered, and a test per verb. `chat_intent_only` client flag. The separate chat key and its labels are dropped (decision 7). |
| AT-C2 | no longer needed | There's no chat key to enrol; pairing stays the v1 bundle with one fingerprint (`sign_key`'s). |
| AT-C3 | fixed in 0.7.2 | `decide` only for clients whose enrolment audit line records the native Allow; 0.7.1-enrolled phones pair again with Replace; test and mutation (§8, "Added to 0.7.2"). |
| AT-C4 | fixed in 0.7.2 | `ws` on every event that has a workspace; test with two orchestrators streaming. |
| AT-C5 | fixed in 0.7.2 | A per-turn stateful scrubber over the accumulated text; a secret split at every offset never reaches a delta; mutation. |
| AT-C6 | fixed in design, 0.7.2b | `turn_delta.part` counts assistant messages within a turn. |
| AT-C7 | fixed in design, 0.7.2b | `RESPONSE_CAP` 768 KiB on every response; `max_bytes` on list routes; message text whole up to 256 KiB, then a text route; capped `/state` and `/snapshot` lists; oversized queue items window-only; media in 768 KiB ranges. |
| AT-C8 | confirmed | +5 s stays; a succeeded intent's resend returns the stored reply; `replayed_nonce` after a failure has no side effect; the reconnect burst fits. The companion app's `exp` and 30 s offset rules are compatible. |
| AT-C9 | declined, with reasons | A host key would be usable by the same-user agent that runs the fake server, and a real agent can already write the same lure in its own thread. Instead: `install_id` in `GET /api/v1` checked by the companion, a port-owner check, tainted rendering, and approvals only on recomputed Face ID cards. Later-A is reconsidered if a key the PC user can't use ever exists. |
| AT-C10 | confirmed | v1 refuses the token on every route; the legacy feed stays as it is until retirement (§8). |
| AT-C11 | fixed in design, 0.7.2b | `origin` and `tainted` on every message; the full tainted-field list is in `docs/phone-client-protocol.md` §10; R12 covers option labels and titles. |
| AT-C12 | confirmed | `dev` is 1–64 of `[A-Za-z0-9._-]`; `pop_s` is required exactly when `sign_key` is present; the window shows `sign_key`'s fingerprint; `client_enrolled` goes to every client for every kind. |

**The user's tab decisions** (§9.7–9.10):

| ID | Handled | How |
|---|---|---|
| T7 (one Face ID per session) | designed, 0.7.2b | The API is unchanged (one signature, nonce and ts per intent); the iOS session context, its lock rules (leaving the tab, 15 min without input, the 30-minute cap, §9.12), one tap per signature, the lost-phone procedure and the honest cost are in §8 0.7.2b. It overrides red-team M3. |
| T8 (paused chat) | designed | A phone `chat` intent runs while paused and is signed inside the Face ID session. |
| T9 (memory-only history) | noted | Phone-side; the tab reloads by `messages?before=` within the response cap after each launch. |
| T10 (legacy dropped) | planned | §8, "Retiring the legacy routes"; `orchestrator-api.md` marks the legacy signed routes deprecated. |
| T11 (chat key dropped) | decided | Recorded as the user's decision (§9.11). |

**Review of 782cd60** (review-phone-design, FIX-REQUIRED; `docs/review-log-api.md`, 2fcab8a;
IDs are the review's, prefixed `RP-`):

| ID | Handled | How |
|---|---|---|
| RP-HIGH | fixed in design, 0.7.2b | The decisions switch exists for every workspace kind, off by default, window-only on, `stop` off; tests in a development workspace and a mutation that restores the business-only check (§8 0.7.2b, §1.2). |
| RP-MED1 | fixed | `PUT /kill-switch`: the body picks the kind (`on:true` → `control`, `on:false` → `kill_all`), both cross-over signatures give `bad_signature`, tested (§3.6, §8). §1.6's one-kind rule is otherwise unchanged. |
| RP-MED2 | fixed in design, 0.7.3 | `setreq` signs `lp(target)`, taken from the stored request; a vector pair with equal `fields_hash` and different targets, and a test. The vector lands with 0.7.3's vectors, since no code builds the 0.7.3 strings yet. |
| RP-MED3 | fixed in design, 0.7.2b | `chat_op` signs a `subject`: `question_hash` over the question's typed fields (re-review: not the raw JSON) for `answer`, the entry-text hash for `need_answer`; a mismatch gives `stale_view`. |
| RP-MED4 | fixed | The tab locks on leaving the tab (another the companion app tab or out of the app) and after 15 minutes with no user input (§8, §9.7 clarification). |
| RP-MED5 | fixed | One tap per signature on the intent's own control; the context belongs to the tab and `orch_sign_key` only; nothing outside the tab can sign; the Share extension asks Face ID every time; added to the companion app's A5 red team. |
| RP-MED6 | fixed | The lost-phone procedure (revoke both the v1 and the legacy client, `stop` clients turn every phone switch off, re-pair with Replace), and a session cap, set by the user at 30 minutes (§9.12). |
| RP-MED7 | fixed | The iPhone plan's body (private, not in repo) brought in line (`orch_sign_key`, the session context, no chat key, the hand-off file, the legacy feed going); decision 7 overriding M3 is noted here and in the hand-off. |
| RP-LOW1 | fixed | Dropping the chat key is recorded as the user's decision (§9.11). |
| RP-LOW2 | fixed | Test: `chat_intent_only` is on by default for "Phone (companion app)". |
| RP-LOW3 | fixed | `input_clipped` comes from the real input's length, never the marker text; test and mutation. |
| RP-LOW4 | fixed | `stale_view` and `epoch_changed` are check 11 and don't use the nonce (C8 bullet). |
| RP-LOW5 | fixed | A request-auth handoff in a paused business workspace gives `workspace_paused`; a `chat_op` handoff runs. |
| RP-LOW6 | fixed | `answers` everywhere; §3.5 bodies carry `payload_hash`, `base_hash` and `files_hash` as shipped. |
| RP-LOW7 | fixed | `chat_op` `edit` binds `thread_epoch` (`epoch_changed`). |
| RP-LOW8 | fixed | App-wide ops use the app-wide switch and `"*"`; the decisions switch doesn't apply to 0.7.3 kinds; a `setreq` signs the route's `ws`, also for app-wide ops. |
| RP-LOW9 | fixed | `notes` and `lessons` are out of 0.7.3 (window only for now); `schedule` also needs `chat`, its thread must be in the workspace, and its message is "via". |
| RP-LOW10 | fixed | Free text is raw UTF-8 inside `lp()`; lists are `lp(count)` then `lp(element)` each. |
| RP-LOW11 | fixed | Media fetch refuses files with more than one hard link, checked on the opened handle; test and mutation. |

## Appendix B. Re-review of 94e8e9d

The verdict was: 0.7.0 ready, 0.7.1 after N1–N5, 0.7.2 blocked by X1. Every item is
fixed in this revision. IDs are the re-review's own and are separate from Appendix A's.

| ID | Handled | How |
|---|---|---|
| X1 | fixed | The Allow dialog takes the fingerprint the phone shows, **typed** into its own entry class with keys that `GetCurrentInputMessageSource` reports as a hardware keyboard (`IMDT_KEYBOARD`, `IMO_HARDWARE`); a submit enrols only on a constant-time match (review-072a). Against keystroke redirection: focus starts on Cancel (the default button), keys type nothing for 1 s after each activation or entry focus, and Enter doesn't submit (review-072a-rr1). Allow is its own class and acts only on a hardware mouse or touchpad click on itself; moving any of the dialog's windows clears the entry (review-072d), and so does another process's window covering it (review-072a-rr3). Neither the dialog nor the pairing view shows a phone's fingerprint (§1.3 steps 4–5). §1.8 states what this guarantees and its limits (UIAccess input, process memory, a code you were dictated and then click Allow for). 0.7.2 tests each bypass route. |
| N1 | fixed | `queued/{id}/now` and `DELETE` act only on the client's own messages, and held messages stay held while paused (§3.3), with tests. |
| N2 | fixed | A cache per key; GETs aren't stored; stops and intents never get "cache full" (§1.7). |
| N3 | fixed | `thread_epoch` on every message; `epoch_changed` (§4). |
| N4 | fixed | In 0.7.0 the harness runs only over the legacy signed routes (§8). |
| N5 | fixed | Self-revoke of a client with a `sign_key` needs an intent or the window (§3.1); `revoke` kind and label added. |
| S1 | fixed | The `need` intent covers `entry_kind` and a hash of the entry text, recomputed on the phone (§1.6). |
| S2 | fixed | `PUT /kill-switch {on:false}` is removed and `kill_off` is no longer an action; resume goes per workspace through `pauses/outbound` (§3.6). |
| S3 | fixed | `chat` is granted per workspace only, and the warning mentions reach into other workspaces through the cross-workspace rules (§1.2, §1.3). |
| S4 | fixed | Answering an alert entry needs `intent:need` with `action=answer` (§3.4). |
| nit: kill_switch text | fixed | Status-only clients get counter events with `text` removed (§3.9). |
| nit: kind and route | fixed | The kind must match the route (§1.6). |
| nit: queue flag | fixed | `lp(queue)` is in the `chat` intent. |
| nit: revoked_client | fixed | Relays drop a client on `401 revoked_client` (§1.3). |
| nit: hash_v 1 | fixed | v1 refuses to sign `hash_v` 1 items (`old_hash_version`); for v2 items the phone shows no `tldr` (§1.6). |
| nit: inbox | fixed | Noted as an intent for the companion app parity, not safety (§3.5). |
| nit: history() | fixed | Build note in §4: a `mid`-to-offset index if needed. |
