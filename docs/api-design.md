# Orchestrator public API: design (revision 2)

Status: **design, revised after two reviews** (`api-review.md`: B1–B6, S1–S18, N1–N9, R1–R17,
C1–C7; then the re-review of 94e8e9d: X1, N1–N5, S1–S4 and nits, in Appendix B). Appendix A records how each item was handled. The API is to be built from this
after 0.6.8 ships. The phone app (§7) stays design-only, inside Atlas, and nothing about it
gets built without the user's go-ahead. Written 2026-11-29.

## TL;DR

Orchestrator gets a small, versioned API at `/api/v1` that programs you pair can use:
Atlas, scripts, a Stream Deck, a Telegram bot. You pair each program in the window and
compare a fingerprint. It gets its own key and only the permissions you tick, per
workspace. The API never trusts the shared token or an agent's MCP secret, so 0.6.7's rule
holds.

The design assumes any key stored on the PC can be used by an agent. So programs on the PC
can read, stop, tidy up and (with a warning) chat. Anything that approves, resumes or hides
an alert needs a Face ID signature from your phone over values the phone checked itself.

Reconnecting works the way Atlas does it: whole snapshots with a `rev`, plus "messages after
id X" per thread, with no extra log to store.

**Recommendation:** three small releases. 0.7.0 is a security refactor with no new routes.
0.7.1 adds pairing, reads, stop, tidy-up actions and chat. 0.7.2 adds phone-signed
decisions, which matches what Atlas can do today. Settings, spending and admin stay in the
window until someone needs them. The current Atlas routes keep working unchanged.

## What you could do with it

- **Stream Deck:** a button showing how many things need you, red when one is urgent; a kill
  switch button; a "show Orchestrator" button.
- **"Hey Siri, stop the business":** through Atlas, the kill switch goes on. Turning it back
  on asks for Face ID.
- **Atlas by voice:** "What needs me?" reads the Needs you list. "Approve the mug listing"
  reads you the one-line summary, then asks for Face ID.
- **A Telegram bot or a script** that chats with your threads (you're warned at pairing that
  an agent on the PC could use it too).
- **Home Assistant:** a lamp turns orange when a deadline is at risk.
- **A nightly script** that saves your usage numbers.
- **Later, if you say go:** the Atlas app on your phone showing all your workspaces and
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
   user's "you" privileges needs a **phone** signature: a Secure Enclave key with Face ID
   on every signature.
3. **An approval records the hash the user saw**, and a phone signs only values it built
   from typed fields and checked itself. That's Atlas's pitfall 6 (atlas-connection-design
   §3, §5), and it's what closes the fake-server attack (§1.6).
4. **The window stays the only place to enrol, widen scopes, change settings, spend or
   administer.** v1 adds no route for those (§3.8).
5. **The audit log is append-only and hash-chained, and secrets are redacted everywhere**,
   on read as well as on write (§3.9). Every v1 write is logged with `via=client:<fp>`.
6. **Business mode makes no outbound calls of its own.** v1 adds none; webhooks are cut.

**The rule that sorts every route: stopping is easy, going is signed.** Pausing, the kill
switch going on, stopping a turn and revoking a client are always allowed. Resuming,
approving and hiding an alert need a phone.

### 0.1 Sources

Atlas sources are read-only, at HEAD 3810d91, as summarised in
`agent-business/integrations/atlas-connection-design.md`. "WIRE" means
`atlas/remote/spec/WIRE.md`.

| This design | Atlas source | Taken |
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

**Not Atlas's, and labelled as Orchestrator's own:** scopes; request signing for reads; the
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
- A revoked id or key can't be enrolled again.
- `last_used_at` is updated at most once a minute.
- **There are no shared-secret (HMAC) clients** (B6). To verify an HMAC the server must keep
  the secret, which makes a second copy that agents can read in state.json and adds nothing
  over an on-PC key. Stream Deck plugins, Home Assistant and Python can all sign P-256.
- **Legacy phones** (enrolled for `/api/business`) are listed in the same Clients pane but
  stay **legacy-only**. Their key signs only the `atlas-orch/v1|…` strings on the legacy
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
| `decide` | approve or reject (single and batch), revise, resume or unpause, kill switch off, manual done, inbox, alert Needs you actions, resolve, and "you" chat | a `sign_key` (phone), and the workspace's "Allow approve / reject from paired phones" switch on | 0.7.2 |

- Every scope implies **`status`** only, not `read` (S5).
- **Only scopes the running release implements can be ticked** (S17). In 0.7.1, `decide`
  isn't offered.
- `spend`, `settings` and `admin` **don't exist in v1** (C6, §3.8).
- **The phone-decisions switch gates v1 too** (S4). Turning it off stops v1 decisions in
  that workspace at once, and it can always be turned off over the API with `stop`. It can
  only be turned on in the window.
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

### 1.3 Pairing (paste pairing, in the window only)

Pairing is paste-only in 0.7.x (B5, C4). QR pairing, which needs a listener the phone can
reach, is deferred (§8 Later-A).

1. **Start.** You click **Settings → Clients → Pair a client**, type a name (S14) and pick:
   *Program on this PC* or *Phone through Atlas*.
2. **Challenge.** The window shows `orch-pair:v1:<install_id>:<challenge>`.
   - `install_id` is 16 random bytes, made once per install, in Crockford base32.
   - `challenge` is 10 random Crockford characters.
   - The challenge is valid **10 minutes**, one at a time (N7). It isn't a secret, only
     freshness. Still, it's delivered straight to the pairing view (`evaluate_script` into
     that window), never broadcast on the hub, logged or stored (B3).
3. **Bundle.** The program makes fresh keys and returns
   `{"v":1, "dev", "read_key", "sign_key"?, "pop_r", "pop_s"?}` with
   `pop_x = ECDSA(key_x, "orch/v1 enroll-pop\0" ‖ lp(install_id) ‖ lp(challenge) ‖ lp(dev) ‖ lp(read_key) ‖ lp(sign_key or ""))`.
   - **Phone through Atlas:** Atlas desktop makes `read_key` on the PC. The phone makes a
     **fresh** Secure Enclave `sign_key`, which is not its legacy business key (R2), and
     signs `pop_s` with Face ID. Atlas desktop assembles the bundle.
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
     WebView button (S15; Atlas H2), and **you type the fingerprint your phone shows**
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
       Moving, resizing, showing or hiding the dialog, the entry or Allow clears the entry
       and restarts the second, so a window slid under your pointer has nothing typed in it.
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
     (Atlas desktop) drops whatever it holds for that client: push token, approver id,
     cached keys (R17). Any later request from a revoked client gets `401 revoked_client`.
     Relays must treat that reply the same way and drop the client, in case they missed
     the event.
   - **Replace:** a new client can be marked as replacing an old one. The old one stays live
     until the new one first authenticates, then goes in a single write (qr-pair.md §3.5).

### 1.4 Signing rules (all strings)

From WIRE §1, §2 and §9:
- `lp(x)` is a u32 big-endian length, then the bytes.
- **Labels are a fixed set**, each ending in `\0`, with no variables inside a label (R2):
  `orch/v1 req\0`, `orch/v1 enroll-pop\0`, `orch/v1 decide\0`, `orch/v1 batch\0`,
  `orch/v1 control\0`, `orch/v1 revise\0`, `orch/v1 done\0`, `orch/v1 inbox\0`,
  `orch/v1 need\0`, `orch/v1 resolve\0`, `orch/v1 chat\0`, `orch/v1 revoke\0`. A test lists them and checks
  that none is a prefix of another.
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
  legacy `atlas-orch/v1` ones included, plus the `payload_hash` vectors. It's shared with
  Atlas, and a test checks every vector.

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
| `revoke` | nothing more, and **no `lp(ws)`**: it revokes the signing client itself (N5) |

All end with `lp(ts) lp(nonce)`.

**Rules:**
- **The kind must match the route.** Each intent route accepts exactly one `kind`, and any other gives `401 bad_signature`, so a signature for one verb can't be used on another route. The server also rebuilds the string under the **route's** kind, never the header's.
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
2. client known (and verified: it has its `CLIENT_ENROLLED` line);
3. not revoked; it has a `sign_key` paired through the native Allow (C3); the kind is
   this route's;
4. ts window;
5. start + 1 s (steps 1–5 run before the body is read, which is capped per route);
6. grant for this workspace and scope;
7. the decisions switch;
8. signature;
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
    with Atlas's id can't lock Atlas out.
  - There are no per-IP limits: every request comes from 127.0.0.1 (loopback, and Atlas
    desktop).
  - Unknown client ids share one small global bucket, so a probe can't flood the audit log.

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
    dialog says so.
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
  line. That raises the bar but doesn't close it (the same known limit as phones).
- **An agent can rewrite instance.json** to point Atlas desktop at a fake server. The fake
  server can't get a usable signature for anything the phone didn't recompute (§1.6), so
  the worst case is a wrong *read* view (and with it, a denial of service). A host key that
  signs responses arrives with Later-A.
- **Atlas desktop sees plaintext** in the gateway model (§5.1). It's the user's own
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
| 401 | `client_auth_required`, `bad_auth_header`, `unknown_client`, `revoked_client`, `stale_ts`, `bad_signature`, `intent_required` |
| 403 | `missing_scope` (names the scope and workspace), `window_only`, `decisions_off`, `origin_refused` |
| 404 | `no_workspace` (also for workspaces outside the client's grants), `no_thread`, `no_item`, `no_need`, `no_attachment`, `no_revision` |
| 409 | `replayed_nonce`, `stale_view`, `not_pending`, `already_answered`, `capacity_failed`, `use_queue_route`, `foreign_revision`, `decide_failed`, `workspace_paused`, `epoch_changed`, `old_hash_version` |
| 412 | `rev_mismatch` (`If-Match` on an unsigned write) |
| 415 | `no_thumbnail` |
| 429 | `rate_limited`, `nonce_cache_full` |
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
| `GET /workspaces/{ws}/questions` · `POST …/questions/{id}/answer` | read / chat | req; **tool-permission and effort prompts** (Allow, Always allow, Deny) are left out and answer `403 window_only`. The agent reads a client's answer as `A (via <name>, not the user): …` | 0.7.1 | `answer` (recorded "via client") |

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
| `POST …/queue/{item}/decision` `{decision, reason, revision?}` | decide | intent:decide | 0.7.2 | `queue_decide` |
| `POST …/queue/decisions` `{items:[…]}` (batch, all-or-nothing validation; covers Atlas's `decide_batch` and approve-low-risk) | decide | intent:batch | 0.7.2 | `queue_decide` × n |
| `POST …/queue/{item}/revisions` `{payload}` | decide | intent:revise | 0.7.2 | `revise` |
| `POST …/queue/{item}/done` | decide | intent:done | 0.7.2 | `queue_done` |
| `POST /workspaces/{ws}/inbox` `{name, data}` (≤ 25 MB, at most 100 MB per client per day) | decide | intent:inbox | 0.7.2 | `inbox_drop`. It's an intent **for parity with Atlas**, which signs inbox, not for safety: a dropped file approves nothing. |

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
| `PUT /kill-switch` `{on:true}` | stop | req | 0.7.1 | **only the client's granted business workspaces** (S8); `scope: "all"` only for a `"*"` grant. `scope: "all"` sets `outbound_paused_all` (the app-wide switch, which covers workspaces added later); so it isn't undone by one workspace's `unpause`: 0.7.2 has to say how an intent clears it (S2's "one workspace at a time") |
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
| `notify_test` `digest_now` | act 0.7.1 |
| `permission` `settings_user` `mix` `configure` `line` `set_notify` `busy_set` `set_digests` `set_lesson_scope` `set_workspace_kind` `set_capacity` `set_budget` `schedule` `xws` `notes_user` `lessons_user` | **window only for now** (spend/settings; §8 Later-B) |
| `vault_set` `vault_remove` `orch_reset` `thread_delete` `import` `workspace_close` `update_install` | **window only for now** (admin; C6) |
| `phone_enroll_*` `client_enroll_*` `phone_revoke` `copy` `inbox_clipboard` `pop_out_pane` | **window only, always** |

Busy mode stays window-only. It hides alerts, so it would need `settings` plus a signature,
and the Stream Deck busy button is dropped (S10).

### 3.9 Events (live only)

- `GET /api/v1/events?ws=a,b&types=…` (SSE). It's signed like any GET.
- Event names reuse the feed's snake_case names exactly (`item_created`, `item_decided`,
  `pause_changed`, `kill_switch`, `payment`, `needs_you`, `busy_changed`, `digest`, …),
  plus:
  - `message_created {thread, mid, turn_id, origin}`
  - `message_edited {thread, mid, rev}`
  - `turn_delta {thread, turn_id, n, text}` (`n` counts from 1 per turn)
  - `turn_ended {thread, turn_id}`
  - `thread_changed`, `queue_item_voided`, `client_enrolled {name, fp}`, `client_revoked`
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
    gets the counter events (`needs_you_changed`, `pause_changed`, `kill_switch`,
    `busy_changed`) with their `text` fields **removed**. `kill_switch` keeps only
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

## 4. Reconnect and resume (copied from Atlas, connection design §4)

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
  client reloads, matching Atlas re-sending pending approvals.
- **Atlas's 24 h outbox** isn't needed on Orchestrator's side (R1): the phone fetches by
  `mid` from Orchestrator's stored history, so nothing has to be held for it. Atlas's own
  phone-side outbox keeps working as it does today.
- **Backoff** (design 15 §8): 1, 2, 4 … 30 s with ±20 % jitter, reset on a network change.

## 5. Migration and Atlas

### 5.1 How Atlas actually connects (B4)

```
iPhone (Secure Enclave, Face ID) ──Atlas E2E channel──▶ Atlas hub ──▶ Atlas desktop (on the PC)
                                                                         │ 127.0.0.1
                                                                         ▼
                                                                   Orchestrator
```

- **Today:** Atlas desktop does every GET and SSE with the shared token
  (`atlas_desktop/business/client.py`). The phone signs `atlas-orch/v1|…` strings and Atlas
  desktop forwards them. That all keeps working byte for byte.
- **On v1,** Atlas pairs **one v1 client** (§1.3, "Phone through Atlas"):
  - `read_key`: Atlas desktop's own on-PC key, for reads, SSE, stops and tidy-up;
  - `sign_key`: a **fresh** Secure Enclave key on the phone, separate from the legacy
    business key (R2), for every intent.

  Atlas desktop forwards intents unchanged. Orchestrator verifies the phone's signature,
  and Atlas holds no authority.
- **Off the PC means through Atlas only** (the user's decision; R14). Orchestrator opens no
  port beyond 127.0.0.1. Tailscale is dropped.

### 5.2 The legacy routes

- **`/api/business/*` stays byte for byte:** the same token, signing strings, errors, events,
  snapshot and nonce store. Its handlers become thin adapters that build a `ClientProof` from
  the verified legacy signature and call the same core as v1. The
  `business_feed_routes_are_read_only` test is unchanged.
- **Legacy phones stay legacy-only clients** (§1.1). Revoking one in the Clients pane revokes
  its legacy key. A v1 client is separate, with its own keys.
- **Mapping for when Atlas moves:**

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
  HANDOFF rule. There's no deprecation date: the legacy routes go only after Atlas's
  `atlas-status.md` says it has moved, and only with the user's yes.

## 6. Agents' side and enforcement

Agents keep their MCP tools and never get a client, a scope, or a tool that touches clients.
The shared token keeps gating the internal `/api/*` routes and the legacy feed only.

1. **A proof type.** Protected functions take `By::Window` (built only in `main.rs` IPC) or
   `By::Client(ClientProof)`. `ClientProof` has a private constructor in `api/auth.rs` and
   is built only after the checks in §1.5 or §1.6. An intent-only action takes
   `ClientProof<Intent>`, so a request-auth proof can't call it. `mcp.rs` can construct
   neither.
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
   to the fake recorder. No test reaches the real Atlas.

## 7. Full-parity mobile client (future, design only, inside Atlas)

The user's goal is an app that syncs exactly with the PC: every feature, all workspaces,
every message the same on both. **It stays design-only until the user says go, and it lives
inside the Atlas iPhone app** (the user's decision; connection design §6).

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
| G8 | Off-LAN through Atlas only | §5.1 | today's Atlas path |

**After 0.7.2 the phone can do everything Atlas's Business tab does today, plus read and
chat in every workspace**, through Atlas desktop as the gateway, with no new transport.

### 7.2 What full parity still needs (each needs a go-ahead)

- **Spend, settings and admin over the API** (§8 Later-B). Without it, those stay "do this
  on your PC" in the app, with a button that brings the window to the front.
- **Message attachments from the phone** (resumable uploads, design 13 §11) and
  content-addressed blobs. These are cut for now (C6). Until then the phone sends files
  through `inbox`.
- **Optionally, an end-to-end session from phone to Orchestrator** (§8 Later-A), if Atlas
  desktop shouldn't see plaintext. In the gateway model it does (§1.8).
- **Never on the phone:** enrolling clients or widening scopes, turning on phone decisions,
  the API key, setup, and opening files on the PC. The reason is the agent threat model,
  not effort.

### 7.3 Inside Atlas: the trade-off

| | Inside Atlas (chosen) | A separate app |
|---|---|---|
| Pairing, Secure Enclave, Face ID | reused (design 13 §5b) | written again |
| Off-LAN, push | Atlas's direct link and APNs, already red-teamed | a new path and a push server, which Orchestrator doesn't want (no outbound) |
| Conflicts | design 14 §6 "Not doing: multi-device sync"; design 13's "no image message type" (the eyes rule); both need exceptions scoped to the Orchestrator tab | none |
| Coupling | ships on Atlas's schedule, inside Atlas's trust boundary | independent |

Inside Atlas the tab keeps its own `sign_key` (R2), so Atlas's own approvals and
Orchestrator decisions can't be confused.

## 8. Build plan

There are three releases, following the review's plan with two deviations: `chat` joins
0.7.1 (the user's decision), and reads include whole-workspace state. Each release ships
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

### 0.7.2: phone-signed intents (Atlas parity)

- **Build:**
  - intents (§1.6) for decide, batch, revise, control, done, inbox, need, resolve and "you"
    chat;
  - the `decide` scope (it needs a `sign_key` and the switch on);
  - the native Allow dialog with the injected-input check;
  - the revision rule;
  - the legacy routes rewired onto the same core;
  - vectors for every intent kind;
  - the orchestrator-api.md v1 section, so Atlas can move.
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
  should close it.

### Later (each needs a go-ahead; not scheduled)

- **Later-A: the session channel and QR pairing** (C4). Only if the phone needs an
  end-to-end session with Orchestrator rather than the Atlas gateway. It would take,
  already decided:
  - a long-lived TPM/CNG host key (cite design 17 §5.2, Remote: R15), with a host
    signature on every response, which closes B2 for reads too;
  - the QR offer delivered to the capture-excluded window by `evaluate_script` only, never
    on the hub, a log or state.json, with no text form until a click, plus a test (B3);
  - the WIRE §3.2 binding rules: the first valid-MAC key binds even if its proof fails, and
    a pending offer can be burned until `exp` + 120 s (N8);
  - session auth by a no-prompt read key, which is **Orchestrator's own, not Atlas's PSK**
    model (R16);
  - fixed labels such as `orch/v1 client-mac\0` (N1);
  - a single writer task per GCM direction, with a concurrent-send test (R6).
- **Later-B: spend, settings and admin.**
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
  - transcripts, read markers, tool-prompt answers and resumable uploads (C6).

## 9. The user's decisions (2026-11-29)

1. Off the PC: **through Atlas only.** Tailscale is being retired and is dropped.
2. A non-Hello PC client **may chat as the user**, with a warning at pairing. Such messages
   are recorded "via client" without "you" privileges; a phone-signed message has them
   (§1.2).
3. The phone app: **design-only, inside Atlas** (§7).

## Appendix A. How each review item was handled

| ID | Handled | How |
|---|---|---|
| B1 | fixed, in part rejected | The user decided that on-PC clients may hold `chat` (§9). The risk B1 names is closed another way: unsigned messages and answers are "via client", without "you" privileges, so they can't run while paused (§1.2). `resolve` needs a phone intent. HMAC clients no longer exist. The rejected part is B1's "on-PC can't hold chat", overruled by the user. |
| B2 | fixed | Phones sign only values they recomputed from typed fields, including `payload_hash` (§1.6), so a fake server can't phish a usable signature. A host-signed response comes with Later-A. |
| B3 | fixed | The pairing challenge goes straight to the pairing view, never on the hub, logs or state.json, with a test. QR and `c` are deferred with the same rule written in (Later-A). |
| B4 | fixed | The intent is the request's authentication (§1.6). The Atlas topology is in §5.1: Atlas desktop's `read_key` plus the phone's fresh `sign_key`. |
| B5 | fixed | Paste pairing only in 0.7.x. QR and the host key move to Later-A. |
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
| R11 | fixed | Fixed push texts; the fake notifier; no real push or real Atlas in tests. |
| R12 | fixed | Control characters rendered visibly; hashes over raw bytes (§3.9). |
| R13 | fixed | One shared `docs/api-vectors.json`. |
| R14 | fixed | Tailscale removed everywhere. |
| R15 | fixed | The host key cites Remote (design 17 §5.2); `hk` cites qr-pair-hubkey.md. |
| R16 | fixed | Session auth is labelled Orchestrator's own. |
| R17 | fixed | `client_revoked` tells the relay to drop its state (§1.3). |
| C1 | adopted | No durable log or global seq. |
| C2 | adopted | Webhooks cut. |
| C3 | adopted | No Hello store or `key_store`; Hello Allow replaced by the native dialog plus a phone key. |
| C4 | adopted | QR, host key, session and off-PC are Later-A; off-PC goes through Atlas. |
| C5 | adopted | Only a reference signer and the vectors. |
| C6 | adopted | Admin and rare routes stay window-only; self-revoke is kept. |
| C7 | adopted | 429 with `Retry-After` only. |
| N3 (0.7.1 build) | changed | `orch_reset` keeps the transcript, so it doesn't restart `mid`s or change `thread_epoch`. The epoch changes only when a transcript is deleted and made again; it hashes the first line, which carries a random `epoch_seed` (§4). |

## Appendix B. Re-review of 94e8e9d

The verdict was: 0.7.0 ready, 0.7.1 after N1–N5, 0.7.2 blocked by X1. Every item is
fixed in this revision. IDs are the re-review's own and are separate from Appendix A's.

| ID | Handled | How |
|---|---|---|
| X1 | fixed | The Allow dialog takes the fingerprint the phone shows, **typed** into its own entry class with keys that `GetCurrentInputMessageSource` reports as a hardware keyboard (`IMDT_KEYBOARD`, `IMO_HARDWARE`); a submit enrols only on a constant-time match (review-072a). Against keystroke redirection: focus starts on Cancel (the default button), keys type nothing for 1 s after each activation or entry focus, and Enter doesn't submit (review-072a-rr1). Allow is its own class and acts only on a hardware mouse or touchpad click on itself; moving any of the dialog's windows clears the entry (review-072d). Neither the dialog nor the pairing view shows a phone's fingerprint (§1.3 steps 4–5). §1.8 states what this guarantees and its limits (UIAccess input, process memory, a code you were dictated and then click Allow for). 0.7.2 tests each bypass route. |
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
| nit: inbox | fixed | Noted as an intent for Atlas parity, not safety (§3.5). |
| nit: history() | fixed | Build note in §4: a `mid`-to-offset index if needed. |
