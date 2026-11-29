# Orchestrator public API: design

Status: **design, for review.** The API is meant to be built from this after 0.6.8 ships and
the design has been reviewed. The phone app (§7) is future design only, and nothing about it
gets built without the user's go-ahead. Target: 0.7.x. Written 2026-11-29.

## TL;DR

Orchestrator gets a real, versioned API at `/api/v1` that any program you pair can use:
Atlas, a script, a phone app, a Stream Deck button, a Telegram bot, other people's tools.
It covers everything the window can do: chats, threads, Needs you, the queue and decisions,
settings, busy mode, digests, pauses, the kill switch, usage, notes and lessons, workspaces,
and a live event stream. It doesn't weaken 0.6.7's rule, because the API never trusts the
shared token or an agent's MCP secret. Every client is paired in the window, where you check
its fingerprint. Each client gets its own key and only the scopes you tick. Anything that
approves, spends, changes a safety setting or destroys something needs a signature that
covers exactly what the client showed you, and the riskiest actions also wait for a click in
the window or on your phone. Pairing, transport, signing, replay and reconnect copy Atlas's
red-teamed connection model (QR pairing with a burn-on-second-use code, fingerprints
computed on each device, signed confirms, labelled signatures, strict sequence numbers).
The API is also built so that a future phone app can mirror the PC exactly: every window
action, full history, and an event log that replays from a sequence number. **Recommendation:**
build it in 5 releases, starting with pairing plus read-only access (0.7.0). Each release
ships and gets reviewed on its own. The current Atlas routes keep working unchanged the
whole time.

## What you could do with it

- **Stream Deck:** a button that shows how many things need you and lights up red when one is
  urgent. A second button is the kill switch, and a third turns on busy mode for 2 hours.
- **"Hey Siri, stop the business":** an iOS Shortcut turns the kill switch on. Stopping is
  always allowed. Starting again asks for Face ID.
- **Atlas by voice:** "What needs me?" reads the Needs you list. "Approve the mug listing"
  reads you the one-line summary, then asks for Face ID.
- **A Telegram bot** that sends your digests and lets you answer an agent's question by
  replying to the message.
- **Scripts:** `orch send dock "run the tests"`, `orch needs`, `orch watch` for a live feed in
  a terminal, or a nightly script that saves your usage numbers to a spreadsheet.
- **Home Assistant:** a lamp turns orange when a deadline is at risk.
- **Two-device approvals:** a script on the PC asks to spend, and your phone gets the
  "confirm?" prompt.
- **Webhooks**, off until you turn them on: Orchestrator tells another service (Zapier,
  n8n, your own server) when something happens.
- **Other people's integrations:** an OpenAPI file and small Python and TypeScript libraries
  mean anyone can build a client, and none of them can do more than you allow.
- **Later, a phone app that is the PC:** all your workspaces and every message the same on
  both, live both ways, with nothing missed after the phone was offline (§7; not built
  until you say go).

---

# Technical design

## 0. Ground rules this design keeps

From HANDOFF.md ("Security model", "Decisions and their reasons", "Phone signing"):

1. **Agents hold the shared HTTP token** (instance.json, their MCP config) and, since 0.6.7,
   their own per-session MCP secret. Neither may ever authorise anything on `/api/v1`.
2. **Approve, spend, enrol, set secrets and change safety settings go only through
   user-controlled paths.** Today that's wry IPC. v1 adds one more: a request signed by a
   client you enrolled in the window. The window stays the only place to enrol a client or
   widen what it may do.
3. **An approval records the hash the user saw** (`payload_hash` / `queue::content_hash`),
   never a recomputed one. v1 extends this "sign what you saw" rule to every signed write.
4. **The audit log is append-only and hash-chained, and secrets are redacted everywhere.**
   Every v1 write is logged with `via=client:<fingerprint>`.
5. **Business mode makes no outbound calls of its own.** Webhooks are the user's own
   configuration, like the ntfy/Telegram push that already exists. Agents can't create,
   edit or trigger them.

**One rule that sorts every route: stopping and tightening are easy; going and loosening are
signed.** Pausing, turning the kill switch on, lowering a budget and revoking a client are
always safe. Resuming, raising a budget, loosening a permission and approving are not.

### 0.1 What's taken from Atlas, and where

The user asked for the connection model to follow Atlas's, which has been red-teamed hard.
All references are to `D:\dev\Atlas` (read-only). "WIRE" means `atlas/remote/spec/WIRE.md`.

| This design | Atlas source | What's reused |
|---|---|---|
| §1.3 QR pairing | design 13 §5b; plans/qr-pair.md §1, §3.1–3.6; plans/qr-pair-hubkey.md §1–5 | the code is a commitment to a per-offer host key; the client verifies the host proof before registering; 180 s, single use, burned or "contested" on a second device; the window is excluded from screen capture |
| §1.3 the client's key | design 13 §5 step 4; design 17 §5.2; WIRE §3.2 | Secure Enclave P-256 with `.biometryCurrentSet`; a bind or proof-of-possession signature over the transcript; the code is only a MAC key and is never sent |
| §1.3 fingerprints | qr-pair.md §1.2; reviewer-pair.md (the 50-bit note) | 50-bit fingerprint of the client's *own* key, computed on both ends; the client never displays the server's value; no short SAS over the transcript (grindable) |
| §1.3 signed Allow | qr-pair.md §10.1–10.3; WIRE §3.3; design 17 §5.4 | the PC-side confirm is a Windows Hello signature, not a UI boolean; buttons ignore injected input; no "enforce once enrolled" mode |
| §1.5 session channel | design 13 §4.1–4.4, §9 | hello/challenge/auth with a transcript hash; X25519 then HKDF to per-direction AES-256-GCM keys; exact-next sequence numbers; key update; close codes; no oracle for unknown clients |
| §1.5 intent signatures | design 13 §6.3; WIRE §1, §2, §4.2, §7.9 | labelled, `\x00`-terminated, length-prefixed signing strings; ±120 s; check order; strict DER with no deduping on signature bytes; in-session action counter |
| §1.6 replay | design 15 §4.1 (R3); redteam1 M1, M8; qa/approval-mirror-redteam.md LOW-4 | 15-minute nonce LRU plus "refuse anything stamped before start + 1 s", because the cache is in memory; verify before acting |
| §1.6 reconnect | design 13 §4.4, §6.1–6.3; design 15 §8 | backoff 1, 2, 4 … 30 s ±20 %; resend pending decisions on connect; idempotent sends by a client-made id; feature negotiation |
| §6.5 off-LAN | design 15 §1, §4, §4.1–4.3; design 17 §4.2, §5.7, §5.11 | a pinned self-signed TLS front with an SNI knock that answers nothing on failure; the relay sees ciphertext and metadata only |
| §7.4 attachments | design 13 §11.2–11.6 | offset resume, SHA-256 check, `.part` then rename, flow window |

**What Atlas doesn't have, and this design adds** (marked as Orchestrator's own wherever
it appears):
- Per-request HTTP signing for scripts. It follows Atlas's label and length-prefix pattern,
  but the canonical string is new.
- Scopes.
- A durable, replayable event log with sequence numbers. Atlas resyncs chat with `turn_id`
  dedup and a bounded queue, not a cursor (design 13 §6.2; design 16 §6.1 only sketches
  `thread.fetch {before}`).

## 1. Clients and auth

### 1.1 What a client is

A client is a record in `state.json → clients[]`:

```json
{
  "id": "c_7Q2M9K",
  "name": "Stream Deck",
  "kind": "key" | "secret" | "phone",
  "read_key": "<base64 x963 P-256>",           // kind key/phone: session and request auth, no prompt
  "sign_key": "<base64 x963 P-256>",           // kind key/phone: intents, Face ID / Hello per signature (may equal read_key for software keys)
  "host_pin": "<sha256 of the host key the client pinned>",
  "secret_hash": "<argon2id of the secret>",     // kind secret
  "fingerprint": "8G330-F4H78",
  "key_store": "secure-enclave" | "windows-hello" | "tpm" | "software",   // what the user picked
  "scopes": ["read", "stop", "act"],
  "workspaces": ["*"] | ["orchestrator-09525dbb"],
  "relaxed": ["PUT /busy"],         // routes where this client may skip the signature (§2.3)
  "confirm_all": false,             // the user can force a window confirm for everything
  "created_at": 1795887000, "last_used_at": 1795890000, "last_used_ip": "127.0.0.1",
  "revoked_at": null
}
```

- Orchestrator stores only the **public key** or a **slow hash of the secret**. A private key
  never touches Orchestrator's data.
- Revoked ids and keys can't be enrolled again (same rule as phones today).
- `last_used_at` updates at most once a minute per client, so reads don't churn state.json.

### 1.2 Credential kinds

| Kind | How a request is authenticated | Highest scopes it can hold | Meant for |
|---|---|---|---|
| `phone` / `key` | the session handshake, or ECDSA P-256 over the request string (§1.5); intents with the sign key | all | Atlas, phone apps, the CLI with a Hello or TPM key, SDK clients |
| `secret` | HMAC-SHA256 with a 32-byte per-client secret, over the same string | `read`, `stop`, `act`, `chat` | small tools that can't do P-256 easily (Stream Deck plugins, Home Assistant) |

A **secret** client can never hold `decide`, `spend`, `settings` or `admin`, and can't sign
an intent (§2.2). The reason is that a secret is symmetric: it sits in a config file, where
anything running as you can read it.

There's **no bearer-token kind.** Even an iOS Shortcut gets either an HMAC secret (Shortcuts
can't do HMAC natively, so it goes through Atlas or a tiny relay), or it talks to Atlas,
which holds a key.

### 1.3 Pairing, in the window only

Enrolment starts only from a button in the window, and the final Allow is an IPC op
(`client_enroll_confirm`, on the protected list). Following Atlas's QR v2 and Remote
enable (design 13 §5b; WIRE §3), the flow is:

**The host key.** Orchestrator gets its own long-lived P-256 **host key**. It's a TPM key via
CNG, non-exportable, named `Orchestrator.Host.v1`, like Atlas's `Atlas.RemoteHost.v1`
(plans/atlas-remote-v1.md §2.4). Clients pin its hash at pairing, and every session proves
it (§1.5). That stops an agent from pointing clients at a fake server by editing
instance.json (§1.4).

1. **Offer.** The user clicks **Settings → Clients → Pair a client**. The window shows a QR
   code and the same text:
   `ORCH1:` + base64url(JSON) with exactly the keys
   `{"v":1, "hosts":[…], "port":…, "hk": b64u(SHA-256(host key X9.63)), "n": b64u(16 B), "c": b64u(32 B), "exp": <unix s>}`.
   Any extra or missing key makes the client refuse it (WIRE §3.1).
   - `c` is a fresh 32-byte code, used **only as a MAC key** and never sent, logged or
     stored (WIRE §3.2; redteam1 H3).
   - The offer lives 180 s, in memory only. There's one live offer at a time, at most 5
     offers per 10 minutes, and 3 failed attempts burn it (qr-pair.md §3.1).
   - The QR window uses `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`. If that call
     fails, no code is made. It hides on expiry, minimise and close, and it never goes to the
     clipboard, a toast or a push (qr-pair.md §1.3, §3.6).
2. **Client checks the host.** The client opens the session channel (§1.5) as
   `pair-<HKDF(c, "orch/v1 pair id")>`. Before it sends anything, it checks three things
   (qr-pair-hubkey.md §3, §5):
   - the host key's hash equals `hk`;
   - the host key's signature over this session's transcript is valid;
   - the host's MAC under `HKDF(c)` is valid.

   If any fails, it stops with "this isn't your Orchestrator".
3. **Client registers.** The client makes a fresh key: a Secure Enclave key with
   `.biometryCurrentSet` on iOS, Hello or TPM on Windows, or software (design 13 §5; design
   17 §5.2). It makes two keys: a **sign key** (biometric per signature) and a **read key**
   (no prompt, for the session). Software stores may use one key for both. It sends
   `{dev, name, read_key, sign_key (65-byte X9.63 each), key_store, mac, pop_r, pop_s}`:
   - `mac = HMAC(HKDF(c, "orch/v1 enroll"), "orch/v1 enroll-mac\x00" ‖ lp(dev) ‖ lp(read_key) ‖ lp(sign_key) ‖ lp(hk) ‖ lp(n))`;
   - `pop_r` and `pop_s` are each key's `ECDSA("orch/v1 enroll-pop\x00" ‖ the same body ‖ lp(TH))`,
     a bind to this session's transcript, so a relayed register fails (qr-pair.md §1.1);
   - **the fingerprint in step 5 is of the sign key**, because that's the key that approves.
4. **Burn rule** (WIRE §3.2). The first valid `(dev, keys)` wins. A valid MAC with any other
   device or key burns the offer, and the window says "a second device used this code"
   ("contested", design 13 §5b). The same pair again is an idempotent duplicate.
5. **Fingerprints, compared by you.** The client shows the fingerprint of **its own key**,
   computed locally. It compares that in constant time with the one the host echoes, never
   displays the host's value, and abandons on a mismatch (qr-pair.md §1.2). The window
   shows the fingerprint it computed: the existing scheme, the first 50 bits of SHA-256(x963
   key), Crockford base32, `XXXXX-XXXXX`, vector `1V9TD-AWNFZ`. Every pairing uses a fresh
   key, which is what makes 50 bits enough (reviewer-pair.md).
6. **You choose scopes and Allow.** You tick scopes and workspaces. Each carries a one-line
   warning, and for keys not marked hardware-backed, `decide`, `spend`, `settings` and
   `admin` say "an agent on this PC could use this". Then you click Allow:
   - The Allow button ignores injected input (`IMO_INJECTED` / Raw Input checks;
     redteam1 H2).
   - From P3, Allow is also a **Windows Hello signature**, `"orch/v1 confirm|allow\x00" ‖
     lp(offer nonce) ‖ lp(H(dev ‖ key)) ‖ lp(H(scopes))`, verified by the app, not a UI
     boolean (qr-pair.md §10.1–10.3; WIRE §3.3). There's no "enforce once enrolled" mode.
7. **Announce.** Every new client is announced to all the other paired clients (an event,
   and a push via Atlas if it's paired), so a pairing you didn't make shows up on your phone
   (design 13 §5b, last bullet). It's also an audit line, `CLIENT_ENROLLED`.

**Secret clients** (HMAC) pair the same way, except that the window creates the secret and
shows it once inside the capture-excluded QR window. **Paste-the-bundle pairing** (today's
phone flow) stays for clients that can't scan, but it's refused for any client asking for
`decide`, `spend`, `settings` or `admin`, because it has no host proof (cf. Atlas refusing
`ATLAS1:` under `pc_pair_key = required`, reviewer-pair.md).

**Revoke and replace.** Atlas's rule (qr-pair.md §3.5): a replacing client keeps the old
one live until the new one first authenticates. Then the old one goes in a single write, and
its sessions close with 4403.

Changing a client's scopes, workspaces, relaxations or `confirm_all` is window-only too.
**Narrowing** (removing a scope, revoking) is also allowed over the API (§3, `admin`), and a
client may always revoke itself.

Existing phones migrate automatically (§5): each becomes a `kind: "phone"` client with the
scopes it effectively has today.

### 1.4 Keeping a credential away from agents on the same PC: the honest version

Agents run as **the same Windows user** as you, with a shell. Against them:

| Storage | Stops an agent from copying it? | Stops an agent from *using* it on this PC? |
|---|---|---|
| A plain file or env var | no | no |
| DPAPI (CurrentUser) | no: any process of yours can call `CryptUnprotectData` | no |
| Windows Credential Manager | no: same user, same API | no |
| TPM / CNG non-exportable key, no UI policy | **yes**: the key can't leave the TPM | no: any process of yours can ask the TPM to sign |
| TPM key with a **Windows Hello user-presence policy** (`KeyCredentialManager`, or NCrypt with the UI-protect policy) | yes | **yes**: every signature needs your face, fingerprint or PIN in a system prompt that agents can't answer |
| A phone's Secure Enclave key with Face ID (Atlas today) | yes | yes, and it's a different device |

So:

- **On the PC, only a Hello-gated key really separates you from your agents.** DPAPI is worth
  having (it keeps secrets out of backups and other user accounts), but it's no defence
  against an agent. The design says so in the pairing screen.
- **Recommended defaults for on-PC clients:** HMAC or software keys get `read` + `stop` (and
  `act`/`chat` if you accept that an agent could use them). `decide`, `spend`, `settings` and
  `admin` on the PC need a Hello-gated key, which means a prompt per signed action. That's
  fine for an approval and too slow for a dashboard, which is why reads use a different
  credential from writes (one client can hold two keys: a no-prompt `read_key` and a Hello
  `sign_key`).
- **Orchestrator can't verify `key_store`.** TPM key attestation exists but is heavy, so the
  field is what the user picked, and it only changes defaults and warnings. A later version
  could check a TPM attestation statement.
- **Limits that remain, and that v1 doesn't make worse:**
  - An agent can **drive the window itself** (UI automation or synthetic input), as it can
    today.
  - An agent can **edit state.json while the app is closed**, for example to add a client.
    That's the same known limit as phones. Mitigation: at startup the app compares
    `clients[]` with an append-only audit record of enrolments and refuses (and flags in the
    window) any client without a matching `CLIENT_ENROLLED` audit line. That raises the bar,
    because the hash chain would have to be forged as well, but a same-user attacker with
    enough patience can still do it.
  - An agent can **rewrite instance.json** to point a client at a fake server, which could
    show a reworded item while relaying the real `payload_hash` for you to sign. Clients
    pin the host key (§1.3) and refuse any session without its proof, so this becomes a
    denial of service rather than a phishing attack. Clients that also recompute
    `payload_hash` from the item's fields (the Phase 3 recipe in orchestrator-api.md) are
    safe even against a bug here.
  - A same-user process can still **ask Windows for a Hello signature** and hope you approve
    a prompt you didn't expect. Atlas calls this "detected, not prevented" (qr-pair.md
    §10.5). Orchestrator does the same: the prompt text names the action, and every refused
    or unexpected signature raises a heads-up.
  - **Open item carried over from Atlas:** whether Windows Hello *face* sign-in completes a
    signature with no deliberate gesture (qr-pair-r16-1-live-check.md, R16-1). Until that's
    settled, treat a Hello key as "user present", not "user intended", and keep the window
    confirm for the default confirm list (§2.4).
  - The real fix is running agents as a **separate, low-rights Windows user** or in a
    sandbox. That's out of scope here, but the API is designed so that change would make it
    airtight with no API changes.

### 1.5 Transport and request authentication

There are two bindings over **one** core (the same route table, scopes, checks and audit):

- **The session channel** (`GET /api/v1/session`, a WebSocket). This is Atlas's model, for
  long-lived clients: Atlas, the phone app, Stream Deck, the CLI's `watch`. It carries RPC
  calls and the event stream on one connection, and it's the only binding offered off the
  PC (§6.5).
- **Signed HTTP** (REST, §3). This is Orchestrator's own, for scripts, curl and other
  people's integrations. It uses the same labels and checks, with no session state.

All signing strings use Atlas's rules (WIRE §1–§2):
- `lp(x)` is a u32 big-endian length followed by the bytes.
- Every label ends in `\x00`, and no label is a prefix of another (a test vector checks
  that).
- Public keys are 65-byte X9.63 points.
- Signatures are strict DER P-256/SHA-256. **Low-S isn't required**, so nothing may dedupe
  on, or use as a key, the signature bytes. Use nonces, sids and counters.

#### Session channel (after Atlas design 13 §4)

1. **Handshake.**
   - The client sends `hello{client, nonce_c(32), ts, epk_c}` (X25519).
   - The server answers `challenge{nonce_s, epk_s, host_sig, mac_s}`.
   - The client sends `auth{sig_c | mac_c}`.
   - The transcript hash is
     `TH = SHA-256(lp("orch/v1") lp("1") lp("x25519") lp(client) lp(nonce_c) lp(nonce_s) lp(ts) lp(epk_c) lp(epk_s) lp(hk))`.
   - `host_sig = ECDSA(host key, "orch/v1 host\x00" ‖ TH)`. The client checks it against the
     pinned `hk` **before** sending `auth` (design 13 §4.2).
   - Key clients answer `sig_c = ECDSA(client key, "orch/v1 client\x00" ‖ TH)`, with no
     biometric prompt (it's the read key, §1.4). Secret clients answer
     `mac_c = HMAC(secret, "orch/v1|client|" ‖ TH)`, which is exactly Atlas's PSK form.
   - An unknown `client` still gets a normal-looking challenge, MACed with a random key, so
     there's no "unknown device" oracle (design 13 §9).
   - `ts` must be within ±300 s and nonces may not repeat. An all-zero DH is refused.
2. **Frames.**
   - Keys are `HKDF(dh, salt=TH, info "orch/v1 c2s" | "orch/v1 s2c")`.
   - A frame is `seq(8, BE) ‖ AES-256-GCM(key, nonce = 0⁴ ‖ seq, body, aad = "orch/v1" ‖ dir ‖ u32 epoch ‖ seq)`.
   - `seq` starts at 0 in each direction and **must be exactly the next one**. A gap, a
     replay, a reorder or a bad tag closes the session (design 13 §4.3). On loopback
     encryption adds little, but one protocol everywhere means one thing to red-team.
   - Key update: hourly or at 2³⁰ frames, `key' = HKDF(key, "orch/v1 key update " ‖ dir)`.
   - A frame holds at most 1 MiB, and at most 64 KiB of JSON from a client.
3. **Calls.** A call is `{"t":"call", "id":n, "method":"POST", "path":"/workspaces/…/decision", "body":{…}, "intent":{…}?}`.
   It's dispatched through the **same** `ROUTES` entry as the HTTP form and gets back
   `{"t":"result", "id":n, "status":200, "body":{…}}`. Events arrive as
   `{"t":"event", "seq":…, …}` (§3.10).
4. **Sessions.** One live session per client: a new one closes the old with 4409 (design 13
   §9). A client that wants two connections pairs twice. The server pings every 20 s.
5. **Close codes** (design 13 §4.4): 4400 bad message, 4401 auth failed, 4403 unknown or
   revoked client (forget the credentials, offer to pair again), 4408 handshake timeout,
   4409 replaced, 4429 rate limited (retry after at least 30 s), 4500 server error, 1001
   restarting.
6. **Features.** Negotiated with `hello.features` and `welcome.features` (design 13 §6). A
   new message type is gated by a feature, with no version bump. An unknown `t` gets an
   error but the session stays up. Unknown fields in a known message are refused.

#### Signed HTTP

Every request carries one header:

```
Authorization: Orch-Sig v=1, client=c_7Q2M9K, ts=1795887000, nonce=kX9r2Qv7LmP0aZ3nYt8wEe, sig=<base64>
```

The signature is over:

```
"orch/v1 req\x00" ‖ lp(client) ‖ lp(METHOD) ‖ lp(path + "?" + query with params sorted)
                  ‖ lp(sha256(body)) ‖ lp(ts) ‖ lp(nonce)
```

- It's a DER ECDSA P-256 signature (made with the read key) for `key`/`phone` clients, or an
  HMAC-SHA256 for `secret` clients.
- `ts`: within **120 s**. `GET /api/v1` returns `server_time` for drift.
- `nonce`: 16–128 characters of `A-Z a-z 0-9 - _`. See §1.6.
- **SSE:** `EventSource` can't set headers, so the client POSTs a signed
  `/api/v1/stream-tickets` and gets a 60-second, one-use `?ticket=`.

#### Intent signatures (both bindings, after Atlas design 13 §6.3 and WIRE §7.9)

Routes marked **sig** (§2.2) also carry an intent, made with the **sign key** (Face ID on
the phone, Hello on the PC):

```
intent = {"ts", "nonce", "seen", "sig"}
sig = ECDSA(sign key, "orch/v1 intent\x00" ‖ lp(client) ‖ lp(METHOD) ‖ lp(route template)
               ‖ lp(path params, canonical JSON) ‖ lp(sha256(body)) ‖ lp(seen) ‖ lp(ts) ‖ lp(nonce))
```

- Over HTTP the intent goes in an `Orch-Intent` header. On the session channel it's the
  call's `intent` field.
- On the session channel it also includes `u32(counter)`, which must go up by exactly 1 per
  intent in that session (WIRE §7.9).
- `ts` must be within ±120 s, and Face ID applies to rejects as well as approves (design 13
  §6.3).

#### Check order

Fixed, after WIRE §4.2 and today's `decide`:
1. format;
2. client known (no oracle on the session channel);
3. not revoked;
4. scope and workspace;
5. ts;
6. `ts ≥ app start + 1 s` (§1.6);
7. nonce unseen;
8. rate limit;
9. request signature;
10. intent signature, with `seen` equal to the current value;
11. confirm policy;
12. the route's own checks.

The nonce is used up only once step 10 passes, so a refused request can be retried with the
same nonce. Nothing runs before step 10 passes ("verify before spawn", redteam1 M8).

#### Never accepted

The `X-Orch-Token` header, `?t=`, an MCP session secret in any header, and the browser UI's
session. `X-Orch-Token` without `Authorization` gets `401 client_auth_required`.

#### Origin and Host

A request carrying `Origin` is refused unless the client registered that origin. There's no
CORS. The Host check stays.

### 1.6 Replay, ordering and reconnect

**Replay** (after design 15 §4.1 R3, redteam1 M1 and M8, and approval-mirror-redteam LOW-4):
- Nonces live in an LRU per client for 15 minutes, shared with the legacy phone routes.
- Because the store is in memory, **any request or intent stamped before the app's start
  second + 1 is refused**, so a restart doesn't reopen a replay window.
- Signed intents also record `(client, nonce)` in the audit log before they act, so a replay
  after a crash is detectable.
- Idempotency is keyed by `(client, nonce)`, never by signature bytes. A retry with the
  same nonce **and** the same body hash within 15 minutes gets the stored first reply.

**Sends are idempotent** (design 13 §6.2):
- `POST …/messages` and `answer` take a client-made `client_msg_id` (8–64 characters).
- An id seen in that client's last 500 sends returns the original message with `dup: true`,
  so a phone can resend safely after a reconnect.

**Reconnect** (design 13 §4.4, §6.1–6.3; design 15 §8):
- **Backoff** is 1, 2, 4 … 30 s with ±20 % jitter, reset on a network change or when the
  app comes to the foreground. On 1001 it's 1, 2, 4 … 60 s.
- **On connect** the server sends `welcome {features, seq_now, app_start}`. The client then
  either asks for events from its last `seq` (§3.10) or reloads.
- **The open decision list is re-sent** in `welcome`, as Atlas re-sends pending approvals, so
  a reconnecting client can't miss one even if its replay window was too short.
- **A network change** (Wi-Fi to cellular) opens the new path first, then closes the old;
  the server's 4409 makes the swap clean (design 15 §8).
- **Atlas's offline reply queue** (100 messages, 24 h, in memory) isn't needed here, because
  the durable event log (§3.10) replaces it.

## 2. Scopes, signatures and window confirms

### 2.1 Scopes

| Scope | Plain meaning | Examples |
|---|---|---|
| `read` | see everything the window shows (secrets stay redacted) | snapshot, threads, messages, Needs you, queue, usage, settings |
| `stop` | make things stop or go quieter, never start | pause outbound or a workspace, kill switch on, stop a running turn, revoke itself |
| `act` | housekeeping on things that already exist | Needs you done/snooze/pin/step/stuck, revise a draft, add a file to a manual task, inbox drop, digest now, test notification, show the window |
| `chat` | **speak as you** | send, edit, answer an agent's question, a new thread with a task, queued messages, schedules, notes, rules and lessons |
| `decide` | approve or reject | queue decisions, batches, low-risk approve-all, cross-workspace requests, confirming other clients' requests (§2.4) |
| `spend` | anything that can cost money or usage | resume outbound or a workspace, kill switch off, API mix, a session's model/effort/backend, raising budgets and usage gates, lines |
| `settings` | change how Orchestrator behaves | busy mode, digests, notification targets, permission levels, lesson scope, workspace kind, other settings |
| `admin` | dangerous or hard to undo | vault, installing an update, deleting a thread, resetting the orchestrator, importing or closing a workspace, listing and revoking clients, webhooks |

- Scopes don't imply each other, except that every scope implies `read` for the workspaces
  it covers. The window offers presets: **Viewer** = read; **Remote control** = read + stop
  + act; **Assistant** (Atlas) = read + stop + act + chat + decide; **Full** = everything.
- A client is also limited to its `workspaces` list. Routes outside it answer
  `404 no_workspace`, the same as a workspace that doesn't exist, so a client can't tell
  which workspaces exist.
- **Agents never get a scope.** No MCP tool lists, creates or uses clients (§4).

### 2.2 Signed intent: "sign what you saw"

All requests are authenticated (§1.5). Routes marked **sig** also need an *intent*
signature (§1.5, "Intent signatures"), which means three things:

1. The client is a `key`/`phone` client and signs with its **sign key** (HMAC is never
   enough).
2. `seen` is the version of the thing the user acted on:

   | Route kind | `seen` is |
   |---|---|
   | a queue decision | the item's `payload_hash` (the existing hash_v 1/2/3 rules) |
   | a batch decision | `sha256hex` of the `id:payload_hash` lines in order, joined by `\n` |
   | manual task done | `files_hash` (as today) |
   | a settings or budget change | the `rev` of the settings or budget resource the client last read |
   | notes or lessons | that document's `rev` |
   | delete / reset / install | the resource's `rev`, or the update's version and SHA-256 |
   | resume / kill switch off | the pause resource's `rev` |

   The server checks `seen` against the **current** value. A mismatch answers
   `409 stale_view`, and nothing happens. What's recorded is the `seen` value that was
   signed (like approvals today), so the approve-while-it-changes race stays closed.
3. The body hash is in the signed string, so the reason, the edited payload or the new
   setting values are covered too.

Responses carry `ETag: "<rev>"` on every resource that has one. Clients send
`If-Match: "<rev>"` on unsigned writes to get the same stale check without a signature.

### 2.3 Relaxations

Per client, the user may mark a few **sig** routes as "no signature needed for this
client", so that a Stream Deck with an HMAC secret can toggle busy mode, for example. The
rules:

- Window only, and the warning says "an agent on this PC could do this too".
- Only routes marked *relaxable* in §3. `decide`, resume, `spend` increases, `admin` and
  loosening permissions are never relaxable.

### 2.4 Window confirms

Routes marked **confirm** don't act straight away. They answer `202`:

```json
{"status": "awaiting_confirm", "confirm_id": "k12", "expires_at": 1795887300,
 "summary": "Stream Deck wants to: raise the weekly budget from $20 to $40"}
```

- The window shows a card with the client's name and fingerprint, the plain summary and
  Confirm / Refuse buttons. An urgent toast says the same, and busy mode doesn't hold it.
- It can also be confirmed by **another client holding `decide`** with a signed
  `POST /api/v1/confirms/{id}` (`seen` = the confirm's hash). That gives the two-device
  pattern: a script on the PC asks, your phone confirms with Face ID. A client can never
  confirm its own request.
- The request expires in 5 minutes. Events `confirm_requested` and `confirm_resolved` go
  out, and `GET /api/v1/confirms/{id}` polls it.
- **Default confirm list:** writing a vault secret, installing an update, deleting a
  thread, resetting the orchestrator, importing or closing a workspace, creating or changing
  a webhook, loosening a permission level, raising a budget or usage gate, adding a
  cross-workspace rule, force-approving an item that failed its capacity check, and
  approving a `careful` item from a key the user didn't mark as hardware-backed.
- The user can add confirms (per client, `confirm_all`) but never remove one from the
  default list.

### 2.5 Window-only, forever

These never get a v1 route:

- Enrolling a client, or widening its scopes, workspaces or relaxations.
- Turning on "Allow approve / reject from paired phones". (Turning it **off** is `stop`.)
- Entering the Anthropic API key, and turning on an off-PC listener (§6.5).
- Setup and login, the clipboard, opening a file in the editor or Explorer, popping out a
  pane, and picking a folder (all local to the window).

## 3. Resources and routes

Base: `http://127.0.0.1:<port>/api/v1`. The port is in instance.json, as today (it isn't a
secret). An optional fixed port is a setting (§6.5). JSON everywhere, UTF-8, Unix-second
timestamps (floats where the feed uses floats today).

`{ws}` is the workspace **id** (`orchestrator-09525dbb`). `{t}` is a thread name, or
`orchestrator` for the workspace's orchestrator. **Every v1 route names its workspace.**
v1 never uses or changes the window's "current workspace" (`app.workspace()`). Doing that
means refactoring the IPC handlers that read the current workspace to take it as a
parameter; IPC passes the window's current one.

Legend: **Scope** is what the client needs. **Sig**: `—` = request auth only, `sig` =
signed intent (§2.2), `sig*` = signed and relaxable (§2.3), `sig/—` = signed only in the
loosening direction. **Confirm**: `C` = always, `c` = only in the case noted.

### 3.1 Meta and clients

| Method & path | Scope | Sig | Confirm | IPC / internal |
|---|---|---|---|---|
| `GET /` | any | — | | version, app_version, server_time, the caller's scopes |
| `GET /openapi.json` | any | — | | the spec (§6.2) |
| `GET /me` | any | — | | the caller's client record |
| `POST /stream-tickets` | read | — | | ticket for SSE/WS (§1.5) |
| `GET /clients` | admin | — | | list, with `last_used_at` and revoked ones |
| `DELETE /clients/{id}` | admin (or self) | sig (self: —) | | revoke (`client_revoke`, new) |
| `PATCH /clients/{id}` (narrow only: drop scopes or workspaces, set `confirm_all: true`) | admin | sig | | new; widening answers `403 window_only` |
| `GET /confirms/{id}` / `POST /confirms/{id}` | the asker / decide | — / sig | | §2.4 |

### 3.2 Workspaces

| Method & path | Scope | Sig | Confirm | IPC / internal |
|---|---|---|---|---|
| `GET /workspaces` | read | — | | `state_json` workspaces |
| `GET /workspaces/{ws}` | read | — | | one workspace: kind, paused, busy, counts, `rev` |
| `GET /workspaces/{ws}/snapshot` | read | — | | the business snapshot (the same shape as the feed, plus `rev`/ETag) |
| `POST /workspaces` `{path}` | admin | sig | C | `import` |
| `DELETE /workspaces/{ws}` (close; files stay) | admin | sig | C | `workspace_close` |
| `PUT /workspaces/{ws}/kind` `{kind}` | settings | sig | c: to `dev` from `business` | `set_workspace_kind` |
| `GET /search?q=&ws=` | read | — | | `/api/search` |

### 3.3 Threads and chats

| Method & path | Scope | Sig | Confirm | IPC / internal |
|---|---|---|---|---|
| `GET /workspaces/{ws}/threads` | read | — | | `all_threads_json` filtered |
| `GET /workspaces/{ws}/threads/{t}` | read | — | | status, model, effort, backend, permission, queued count |
| `GET /workspaces/{ws}/threads/{t}/messages?before=&after=&limit=` | read | — | | `/api/events/{key}` |
| `POST /workspaces/{ws}/threads` `{name, task?, cwd?}` | chat | — | | `thread_create` |
| … with `backend`, `model` or `effort` set | chat + spend | sig | | `thread_create` |
| `POST /workspaces/{ws}/threads/{t}/messages` `{text, attachments?, queue?}` | chat | — | | `send` |
| `PATCH /workspaces/{ws}/threads/{t}/messages/{ts}` `{text}` | chat | — | | `edit` |
| `POST /workspaces/{ws}/threads/{t}/stop` | stop | — | | `/api/stop` |
| `POST /workspaces/{ws}/threads/{t}/resolve` `{resolved, note}` | act | — | | `resolve` |
| `PATCH /workspaces/{ws}/threads/{t}/config` `{backend?, model?, effort?}` | spend | sig | | `configure` |
| `PUT /workspaces/{ws}/threads/{t}/permission` `{level}` | settings | sig/— (tighter: —) | c: looser | `permission` |
| `PUT /workspaces/{ws}/permission` `{level, default?}` | settings | sig/— | c: looser | `permission` (project) |
| `DELETE /workspaces/{ws}/threads/{t}` | admin | sig | C | `thread_delete` |
| `POST /workspaces/{ws}/orchestrator/reset` | admin | sig | C | `orch_reset` |
| `GET /workspaces/{ws}/threads/{t}/queued` | read | — | | queued messages |
| `POST …/queued/{id}/now` | chat | — | | `queue_msg` now |
| `DELETE …/queued/{id}` · `DELETE …/queued` | chat | — | | `queue_msg` remove / clear |
| `GET /workspaces/{ws}/questions?status=open` | read | — | | open ask_user questions |
| `POST /workspaces/{ws}/questions/{id}/answer` `{answers}` | chat | — | | `answer` |
| `POST /workspaces/{ws}/threads/{t}/tool-prompts/{id}` `{allow}` (a Claude Code tool-permission prompt shown in the chat) | decide | sig (`seen`=prompt hash) | | the window's answer to the `approve` permission tool |
| `GET …/threads/{t}/transcript` (JSONL) | read | — | | §7.2 |
| `GET /workspaces/{ws}/schedules` | read | — | | schedules |
| `POST` / `PATCH /{id}` / `DELETE /{id}` on `/workspaces/{ws}/schedules` | chat | sig (DELETE: —) | | `schedule` (a schedule speaks as you later, unattended) |

An answer to an agent's question counts as `chat`, not `decide`. A question that's really an
approval should be a queue item, and the business prompt already says so.

### 3.4 Needs you

| Method & path | Scope | Sig | Confirm | IPC / internal |
|---|---|---|---|---|
| `GET /needs` | read | — | | `needs_all_json` |
| `GET /workspaces/{ws}/needs` | read | — | | `needs_json` |
| `POST /workspaces/{ws}/needs/{id}/{action}` with action `done`, `snooze` `{until}`, `unsnooze`, `dismiss`, `pin`, `unpin`, `step` `{step}`, `stuck` `{text}` | act | — | | `need` |
| `POST /workspaces/{ws}/needs/{id}/answer` | chat | — | | `need` answer |

Entries of kind `decision` and `manual` answer their actions with `409 use_queue_route`,
which points to the queue route. Needs you never becomes a back door to deciding.

### 3.5 Queue and decisions

| Method & path | Scope | Sig | Confirm | IPC / internal |
|---|---|---|---|---|
| `GET /workspaces/{ws}/queue?status=pending\|approved\|rejected\|done\|void&cursor=&limit=` | read | — | | queue |
| `GET /workspaces/{ws}/queue/{item}` | read | — | | ETag = `payload_hash` |
| `GET /workspaces/{ws}/queue/{item}/attachments/{name}?size=thumb\|full` | read | — | | `feed_attachment` |
| `POST /workspaces/{ws}/queue/{item}/decision` `{decision, reason, revision?, force?}` | decide | sig (`seen`=payload_hash) | c: `careful` from a software key; `force` always | `queue_decide` |
| `POST /workspaces/{ws}/queue/decisions` `{items:[{id, decision, reason}]}` (batch, Atlas Phase 4 `decide_batch`) | decide | sig (`seen`=batch hash) | c: as above, per item | `queue_decide` × n, all-or-nothing validation |
| `POST /workspaces/{ws}/queue/approve-low-risk` `{items:[{id, hash}]}` | decide | sig | | `queue_approve_low_risk` |
| `POST /workspaces/{ws}/queue/{item}/revisions` `{payload}` | act | — | | `revise` (a draft; it changes nothing) |
| `POST /workspaces/{ws}/queue/{item}/files` | act | — | | manual file (adds only) |
| `POST /workspaces/{ws}/queue/{item}/done` | act | sig (`seen`=files_hash) | | `queue_done` / manual done |
| `POST /workspaces/{ws}/inbox` `{name, data}` | act | — | | `inbox_drop` |
| `GET /blobs/{sha256}?size=` (Range) | read | — | | attachments and images, only when referenced in a readable workspace (§7.4) |
| `POST /uploads` · `PUT /uploads/{id}?offset=` | chat | — | | resumable upload (§7.4); then reference it in a send |

The decision path is **the same function** the window and the phone use, so the audit line
is `APPROVED q10 by=user via=client:<fp>`, `item_decided` carries `via`, the kill switch
still holds execution, and anything changed after approval is void.

### 3.6 Pauses, kill switch, busy, digests, notifications

| Method & path | Scope | Sig | Confirm | IPC / internal |
|---|---|---|---|---|
| `GET /workspaces/{ws}/pauses` | read | — | | `{outbound, workspace, by, via, rev}` |
| `PUT /workspaces/{ws}/pauses/{target}` `{paused: true}` | stop | — | | `set_outbound_paused` / `set_workspace_paused` |
| `PUT /workspaces/{ws}/pauses/{target}` `{paused: false}` | spend | sig | | same |
| `PUT /kill-switch` `{on: true}` (all business workspaces, `scope: all`) | stop | — | | the tray's switch |
| `PUT /kill-switch` `{on: false}` | spend | sig | | same |
| `GET /busy` | read | — | | |
| `PUT /busy` `{on, minutes}` | settings | sig* | | `busy_set` |
| `GET /workspaces/{ws}/digests` / `PUT` `{times}` | read / settings | — / sig* | | `set_digests` |
| `POST /workspaces/{ws}/digests/send-now` | act | — | | `digest_now` (releasing is safe) |
| `GET /workspaces/{ws}/notifications` / `PUT` `{events, phone}` | read / settings | — / sig | c: when `phone` changes | `set_notify` |
| `POST /workspaces/{ws}/notifications/test` | act | — | | `notify_test` |
| `PUT /workspaces/{ws}/phone` `{feed?, decide?}` | stop (turning off) | — | | `set_phone_feed`/`set_phone_decide`; turning either on answers `403 window_only` |

**Busy mode is `settings`, not `stop`.** It looks like "go quieter", but it holds
notifications, so a hostile caller could use it to hide a deadline or payment alert from
you. That's why `set_busy` is protected today, and it stays signed (relaxable per client).

### 3.7 Settings, usage, money, lines

| Method & path | Scope | Sig | Confirm | IPC / internal |
|---|---|---|---|---|
| `GET /settings` | read | — | | `settings_json` (secrets and api_key: presence only) |
| `PATCH /settings` | settings | sig | c: any `USER_ONLY_SETTINGS` key that loosens | `settings_user` |
| `PUT /workspaces/{ws}/lesson-scope` | settings | sig* | | `set_lesson_scope` |
| `PUT /workspaces/{ws}/mix` `{value, default?}` | spend | sig/— (towards plan: —) | | `mix` |
| `GET /usage` | read | — | | plan usage, capacity, efficiency, timing |
| `POST /usage/refresh` | act | — | | `/api/plan-usage/refresh` |
| `GET /usage/gates` / `PUT` | read / spend | — / sig/— (lower: —) | c: raise | `set_capacity` |
| `GET /workspaces/{ws}/budget` / `PUT` `{day, week}` | read / spend | — / sig/— (lower: —) | c: raise | `set_budget` |
| `GET /workspaces/{ws}/money` | read | — | | `money_json` |
| `GET /workspaces/{ws}/lines` / `POST` / `PATCH /{line}` | read / spend | — / sig | | `line` |

### 3.8 Notes, lessons, cross-workspace, vault, app

| Method & path | Scope | Sig | Confirm | IPC / internal |
|---|---|---|---|---|
| `GET /workspaces/{ws}/notes` / `PUT` `{brief?, rules?}` | read / chat | — / sig (`seen`=rev) | | `notes_user` (the rules steer agents) |
| `GET /lessons` / `PUT` `{lessons?, dev_lessons?, business_lessons?, project_lessons?}` | read / chat | — / sig (`seen`=rev) | | `lessons_user` |
| `GET /xws/rules` · `GET /xws/requests` | read | — | | |
| `POST /xws/requests/{id}/decision` `{allow: once\|always\|deny}` | decide | sig | c: always | `xws` |
| `POST /xws/rules` · `DELETE /xws/rules/{id}` | settings | sig / — | C on add | `xws` (revoking is tightening) |
| `GET /workspaces/{ws}/vault` (names and scopes only, never values) | read | — | | |
| `PUT /workspaces/{ws}/vault/{name}` `{value, scope}` | admin | sig | C | `vault_set` |
| `DELETE /workspaces/{ws}/vault/{name}` | admin | sig | | `vault_remove` |
| `GET /app/update` · `POST /app/update/check` | read / act | — | | `check_update` |
| `POST /app/update/install` | admin | sig (`seen`=version+sha256) | C | `update_install` |
| `POST /app/show` | act | — | | `/api/show` (bring the window to the front) |
| `GET/POST/PATCH/DELETE /webhooks` | admin | sig (DELETE: —) | C on create and when the URL changes | §6.1 |

### 3.9 Coverage check: every IPC op has a home

`send` `edit` `answer` `thread_create` `permission` `settings_user` `mix` `configure`
`resolve` `orch_reset` `thread_delete` `queue_msg` `notes_user` `lessons_user` `import`
`workspace_close` `update_install` `queue_decide` `queue_approve_low_risk` `queue_done`
`line` `set_notify` `notify_test` `busy_set` `set_digests` `digest_now` `set_lesson_scope`
`set_workspace_kind` `vault_set` `vault_remove` `schedule` `set_capacity` `set_budget`
`set_outbound_paused` `set_workspace_paused` `need` `xws` `set_phone_feed`
`set_phone_decide` (off only) → all mapped above.

Window-only (§2.5): `phone_enroll_*` / `client_enroll_*`, `phone_revoke` (it becomes
`DELETE /clients/{id}`), `copy`, `inbox_clipboard`, `pop_out_pane`.

A unit test keeps this list in step with `USER_OPS` plus the `match` in `handle_ipc`
(§8, P1): a new IPC op fails the build until it's mapped or marked window-only.

### 3.10 Events: one durable, ordered log

This is Orchestrator's own design (Atlas has no cursor replay, §0.1), and it's what makes
the phone-parity guarantee in §7 possible.

- **Every change the window renders is an event in one log.** That covers messages
  (including streaming turn output), thread state, Needs you, the queue, pauses, settings,
  usage and clients. Each event gets a global, gap-free `seq` (u64) per install.
  - The window's own hub feed is fed **from the same log**, so the window and any client
    see the same events in the same order, by construction.
  - Streaming token chunks are folded: a `turn_delta` event is kept until its turn ends,
    then compacted into the final `message_created`, so replay stays small.
- **Storage:** an append-only file per month under the data dir (`events/2026-11.jsonl`,
  each line `{seq, ts, ws, event, …}`), indexed by `seq` every 1,000 lines. It's kept 30
  days by default (a setting). Secrets are redacted before writing, as in the audit log.
- **Live:** `GET /api/v1/events?since=<seq>&ws=…&types=…` (SSE, `id:` = `seq`, honours
  `Last-Event-ID`), or `{"t":"subscribe", "since": seq, "ws": […]}` on the session channel.
- **Replay:** the server first sends every stored event after `since` that the client may
  see, in order, then switches to live with no gap and no duplicate. That happens under one
  lock: the server notes `seq_now` and subscribes before reading the file.
- **Gap rule:** the client must see `seq` strictly increase. The server may skip seqs the
  client can't see (other workspaces), so every event also carries `prev` (the previous seq
  *this client* was sent). A client that sees `prev` ≠ its last seq knows it missed
  something and reloads.
- **Too old:** if `since` is older than the retained log, the server sends
  `resync {oldest, seq_now}`. The client then fetches snapshots, each of which carries the
  `seq` it was taken at, and resumes from there. The snapshot and its `seq` are read under
  the same lock.
- **Event names reuse the feed's snake_case names exactly** (`item_created`,
  `item_decided`, `pause_changed`, `kill_switch`, `payment`, `needs_you`, `busy_changed`,
  `digest`, …), so Atlas's handlers carry over.
- **New types:** `message_created`, `message_edited`, `turn_started`, `turn_delta`,
  `turn_ended`, `thread_changed`, `thread_deleted`, `question_asked`, `question_answered`,
  `queue_item_voided`, `settings_changed`, `usage_changed`, `attachment_added`,
  `client_enrolled`, `client_revoked`, `confirm_requested`, `confirm_resolved`,
  `webhook_failed`.
- **Origin:** every event caused by a person carries `origin`: `window`, `tray`,
  `client:<fp>` or `agent:<session>`. When the phone sends a message, the PC window shows it
  live as `message_created {origin: "client:<fp>"}`, and the other way round.
- **Tainted text:** any agent- or buyer-written field is listed in `"tainted": [...]`. Clients
  must not render it as markup or follow its links blindly.
- **Visibility:** a client gets only its workspaces' events, and a `read`-less client gets
  none.

### 3.11 Errors

The body keeps today's shape and adds fields, so current parsers keep working:

```json
{"error": "stale_view", "message": "The item changed since you looked: reload and sign again.",
 "status": 409, "request_id": "r_01J…", "retry_after": null, "docs": "/api/v1/openapi.json#/errors/stale_view"}
```

| Status | `error` codes |
|---|---|
| 400 | `bad_request`, `reason_required`, `bad_cursor` |
| 401 | `client_auth_required`, `unknown_client`, `revoked_client`, `stale_ts`, `bad_signature`, `signature_required` (an HMAC client on a sig route, or `seen` missing) |
| 403 | `missing_scope` (names the scope), `window_only`, `decisions_off`, `origin_refused` |
| 404 | `no_workspace`, `no_thread`, `no_item`, `no_need`, `no_attachment`, `no_revision` |
| 409 | `replayed_nonce`, `stale_view`, `not_pending`, `capacity_failed`, `use_queue_route`, `decide_failed`, `confirm_refused`, `confirm_expired` |
| 202 | (not an error) `awaiting_confirm` |
| 412 | `rev_mismatch` (`If-Match` failed on an unsigned write) |
| 415 | `no_thumbnail` |
| 429 | `rate_limited` |
| 503 | `starting_up`, `shutting_down` |

### 3.12 Pagination

- Cursor-based everywhere a list can grow: `?limit=` (default 50, max 200) and `?cursor=`.
  Replies are `{"data": [...], "next_cursor": "…" | null}`.
- Messages also accept `before=<ts>` / `after=<ts>` (they're ordered by `ts`, which is
  already the message key that `edit` uses).
- Cursors are opaque (base64 JSON with the sort key) and stable under inserts.

### 3.13 Rate limits

Token buckets per client:

| Class | Rate | Burst |
|---|---|---|
| reads | 20/s | 60 |
| unsigned writes | 2/s | 10 |
| signed writes | 30/min | 10 |
| open event streams | 4 per client | — |

- Every reply carries `RateLimit-Limit`, `RateLimit-Remaining` and `RateLimit-Reset`
  headers. A 429 also has `Retry-After`.
- **Failed auth:** 10 bad signatures in 5 minutes locks the client for 15 minutes and raises
  a heads-up in Needs you ("Stream Deck sent 10 bad signatures"). Unknown client ids are
  limited per IP, so a probe can't flood the log.
- **Idempotency:** for writes, the nonce is the idempotency key. Within 15 minutes, a retry
  with the same nonce and the same body gets the stored first reply instead of
  `replayed_nonce`.

## 4. The agents' side

- Agents keep their MCP tools (`/mcp/{key}`, gated by the per-session secret) and nothing
  changes for them. They **never** get a client, a scope, or a tool that lists, makes or
  uses clients, confirms or webhooks.
- The shared token keeps gating the **internal**, unversioned `/api/*` routes the window and
  agents use today, and the legacy feed (§5). `/api/v1` ignores it.

**Enforcement, in code and in tests:**

1. **A proof type.** Protected functions (`queue_decide`, `set_outbound_paused(false)`,
   `vault_set`, …) take a `By` argument: `By::Window` (built only in `main.rs` IPC) or
   `By::Client(ClientProof)`. `ClientProof` has a private constructor in `api/auth.rs` and is
   built only after the scope and signature checks. `mcp.rs` can't construct either, so an
   MCP route that decides doesn't compile.
2. **One route table.** `api/routes.rs` has a single `ROUTES` const of
   `(method, path, scope, sig, relaxable, confirm)`. The router is built from it, the
   OpenAPI file is generated from it, and the tables in §3 are checked against it.
3. **Tests (added to mcp.rs, next to the existing protected-fn tests):**
   - `v1_refuses_agent_credentials`: start a server (the existing `serve()` helper), make a
     thread so a live MCP secret exists, then for **every** v1 route in `ROUTES` (writes
     *and* reads) send: (a) `X-Orch-Token`, (b) the MCP secret header, (c) the MCP secret as
     `Authorization: Bearer`, (d) an `Orch-Sig` header HMAC'd with the shared token, (e) one
     HMAC'd with the MCP secret, (f) `?t=<token>`. Every one must answer 401 and change
     nothing (the state `rev` and the audit log are unchanged).
   - `v1_write_routes_need_their_scope`: a client enrolled with every scope except X gets
     `403 missing_scope` on every route needing X.
   - `v1_sig_routes_refuse_hmac`: a `secret` client with every scope it can hold gets 401 on
     every sig route that isn't relaxed.
   - `v1_has_no_enrol_or_widen_route`: no `ROUTES` entry makes a client or widens scopes;
     `PATCH /clients` with a wider scope gives `403 window_only`.
   - `no_agent_tool_mentions_clients`: no MCP tool name contains `client`, `scope`,
     `confirm` or `webhook`.
   - `client_proof_is_built_only_in_auth`: `ClientProof {` / `ClientProof::new` appear only in
     `api/auth.rs`; `By::Window` appears only in `main.rs`.
   - The existing `http_api_has_no_route_to_queue_decisions` keeps guarding `web.rs`. v1
     lives in `src/api/`, which the test lists separately: there, protected calls must sit in
     functions taking a `ClientProof`.

## 5. Migration

- **`/api/business/*` stays byte-for-byte.** The same routes, token, signing strings
  (`atlas-orch/v1|decide|…`, `|control|`, `|done|`), errors, events and snapshot. Its
  handlers become thin adapters that build a `ClientProof` from the phone's verified
  signature and call the same core as v1. The `business_feed_routes_are_read_only` test
  keeps passing unchanged.
- **Phones become clients.** At first start on 0.7.0, each enrolled phone gets
  `kind: "phone"`, the same id, key and fingerprint, and:
  - scopes `read` + `stop` + `act`, plus `decide` if that workspace's "Allow approve /
    reject from paired phones" is on;
  - `workspaces` set to those with the feed on.

  Revoked phones become revoked clients. One registry from then on: revoking in either list
  revokes both.
- **The same key works on both APIs.** Atlas can move route by route, using the same Secure
  Enclave key with the v1 canonical string. The v1 equivalents of Atlas's signed routes:

  | Atlas today | v1 |
  |---|---|
  | `GET /api/business` | `GET /api/v1/workspaces?kind=business&feed=on` |
  | `GET …/{ws}/snapshot` (ETag, rev) | `GET /api/v1/workspaces/{ws}/snapshot` (same body, same ETag) |
  | `GET …/{ws}/events` | `GET /api/v1/events?ws={ws}` (same events, plus `id` and resume) |
  | `GET …/attachment/{item}/{name}` | `GET /api/v1/workspaces/{ws}/queue/{item}/attachments/{name}` |
  | `POST …/decide` (signed) | `POST …/queue/{item}/decision`, `seen`=payload_hash |
  | `POST …/revise` | `POST …/queue/{item}/revisions` |
  | `POST …/pause` (unsigned or signed) | `PUT …/pauses/{target}` `{paused:true}` (always the client's identity, so `by: "user"` when the client is a `phone`) |
  | `POST …/unpause` (signed) | `PUT …/pauses/{target}` `{paused:false}`, sig |
  | `POST …/manual/{item}/file` | `POST …/queue/{item}/files` |
  | `POST …/manual/{item}/done` (signed) | `POST …/queue/{item}/done`, `seen`=files_hash |
  | Phase 4 `decide_batch` (planned) | `POST …/queue/decisions` |

- **Nonces are shared** between the legacy and v1 routes for the same device, so a request
  can't be replayed across them.
- **`by` on pauses:** on v1 a pause always has a client identity, so it's `by: "user",
  via: "client:<fp>"`. `by: "agent"` stays possible only on the legacy unsigned pause.
- **orchestrator-api.md** gets a "v1" section in the release that ships each v1 phase, per
  the HANDOFF rule. It stays the source of truth for the legacy routes. There's no
  deprecation date: the legacy routes go only when Atlas's `atlas-status.md` says it has
  moved, and only after the user says yes.
- **The internal `/api/*` routes** (browser UI, agents) are documented as "internal,
  unversioned, may change". Third parties are pointed to v1.

## 6. Extras

### 6.1 Webhooks (outbound, opt-in)

- **Off by default and created by the user:** in the window, or over `admin` + sig + a
  window confirm. Agents can't create, edit, read the secrets of, or trigger them. The
  window lists every destination.
- **Why this fits "business mode makes no outbound calls of its own":** webhooks are the
  user's own notification channel, configured by the user, exactly like ntfy/Telegram
  pushes today. They carry events only, never actions. The business rule is about agents'
  actions, and those stay queue items.
- **Config:** `{url, events: [...], workspaces: [...], include_text: false, active}`. Only
  `https://` URLs are allowed, except `http://127.0.0.1`/`localhost` for local tools. No
  redirects are followed.
- **Payload:** the event envelope from §3.10. With `include_text: false` (the default),
  message bodies, tldrs and payment text are left out, leaving only ids, types and counts.
  Secrets are always redacted.
- **Signing:** [Standard Webhooks](https://www.standardwebhooks.com/) headers
  (`webhook-id`, `webhook-timestamp`, `webhook-signature` = HMAC-SHA256 with a
  per-webhook secret, shown once).
- **Delivery:** at least once, retried after 1 min, 5 min, 30 min, 2 h and 6 h. After 20
  consecutive failures the webhook is disabled and you get a heads-up in Needs you.
  `webhook_failed` events go out. Every delivery is in the audit log (URL host, event id,
  status).
- **Busy mode and digests don't hold webhooks** (they're a machine feed), but each one can
  be set to "follow busy mode".

### 6.2 OpenAPI

- `docs/openapi/orchestrator-v1.yaml` is generated from `ROUTES` plus the serde types by a
  test-time generator, and served at `/api/v1/openapi.json`.
- Each operation carries `x-orch-scope`, `x-orch-sig`, `x-orch-relaxable` and
  `x-orch-confirm`.
- A test fails if the committed YAML and the generated one differ.
- The signing scheme is described as a custom `securityScheme`, with the canonical-string
  recipe and test vectors (one P-256 vector and one HMAC vector, in the style of the
  `payload_hash` vectors).

### 6.3 Client SDKs (small, the signing is the hard part)

- **Python** `orchestrator-client`, about 400 lines with one dependency, `cryptography`.
  - `Client.pair(name)` makes a key and prints the bundle.
  - Key stores: `windows-hello` (via `winrt` KeyCredentialManager, optional), `dpapi`
    (labelled "not safe from agents") and `file`.
  - Typed methods: `needs()`, `send(ws, thread, text)`, `decide(ws, item, "approve",
    seen=item.payload_hash)`, and so on.
  - `events()` is an iterator with auto-resume. It reads instance.json for the port.
- **TypeScript** `@orchestrator/client` for Node, Deno and browsers.
  - Uses WebCrypto P-256 with a non-extractable key in IndexedDB for a future PWA.
  - The same API, plus an `EventSource` wrapper that fetches tickets.
- Both ship the test vectors as unit tests. Neither ever reads instance.json's token.

### 6.4 CLI ideas (`orch`, built on the Python SDK, or a Rust binary later)

```
orch pair "laptop cli"          # prints the bundle and fingerprint; confirm in the window
orch status                     # workspaces, paused?, busy?, needs count, usage %
orch needs [--ws biz]           # the list, urgent first
orch send dock "run the tests"  # chat scope
orch answer n4 "yes, go"        # an agent's question
orch queue [--pending]          # with tldr and risk
orch approve q12                # shows the item, then a Windows Hello prompt to sign
orch pause --all                # kill switch on; `orch resume --all` signs
orch busy 2h | orch busy off
orch watch [--types ...]        # live events, tail -f style
orch usage --json               # for scripts and spreadsheets
orch clients                    # list with last-used; `orch revoke c_7Q2M9K`
```

### 6.5 Reaching the PC from off the LAN (later, outward-facing, needs the user's yes)

v1 listens on 127.0.0.1 only, as today. Off-PC clients use **only the session channel**
(§1.5), so whatever carries the bytes sees ciphertext. Orchestrator's host key and the
client's keys make the channel end to end, which is the same property Atlas's Remote relay
has (design 17 §4.2, §5.7, §5.11). There are three ways to carry it, in the order
recommended:

1. **Through Atlas (recommended).** The user's phone already reaches Atlas from anywhere
   over Atlas's direct link. That's a pinned self-signed TLS 1.3 front on 443, with an SNI
   knock that sends zero bytes back on any failure, per-IP limits and a kill-switch file
   (design 15 §4, §4.1–4.3). The user rejected a phone VPN for exactly this reason
   (design 15 §1).
   - Atlas relays an opaque Orchestrator stream: a new message kind, or a new SNI proof kind
     like Remote's `.r` (design 17 §4.4).
   - On the PC, the stream ends at Atlas's companion, which opens an **outbound** loopback
     WebSocket to Orchestrator's `/api/v1/session`. Orchestrator opens no new port.
   - Atlas and its companion see only metadata: who, when, and sizes. They can't forge a
     call (client keys), read it (X25519 end to end), or impersonate Orchestrator (the
     pinned host key). A compromised Atlas can drop or delay traffic. That's the same
     residual as design 17 redteam1 M8, and the gap rule (§3.10) makes drops visible.
   - **What it needs:** an "Orchestrator stream" feature in Atlas (hub, front, companion and
     iOS), owned and red-teamed on Atlas's side. Nothing on Orchestrator's side changes
     beyond the session channel.
2. **Tailscale.** A second Orchestrator listener, off by default and switched on in the
   window only, bound only to the PC's tailnet address, serving only `/api/v1/session`.
   - **What it needs:** Tailscale on both devices, which is a VPN on the phone. Same auth,
     no TLS needed (the channel is already encrypted).
3. **A LAN listener**, bound to one chosen interface and serving only the session channel.
   It's for home use with no Atlas. **What it needs:** a Windows firewall rule that the user
   adds.

Never offered: binding 0.0.0.0, UPnP, the internal `/api/*` routes, `/mcp` or the legacy
feed off the PC (design 17 §5.8). An optional fixed-port setting serves the listeners.

**Push while the phone app is closed.** Orchestrator makes no outbound calls, so pushes go
the way they do now: through Atlas (APNs with no content, "Orchestrator needs you",
design 13 §8), or the user's ntfy/Telegram settings. Webhooks (§6.1) are the generic form.

### 6.6 Use cases, in more detail

| Idea | Client kind | Scopes | Notes |
|---|---|---|---|
| iOS Shortcut "stop the business" | through Atlas (key) | stop | Siri → Atlas → `PUT /kill-switch {on:true}`, no Face ID needed; "start it again" asks for Face ID |
| iOS Shortcut "what needs me?" | through Atlas | read | speaks `count`, `urgent`, `minutes` and today's top 3 |
| Stream Deck | secret | read, stop, act (+ relaxed `PUT /busy`) | buttons: needs count (from SSE), kill switch, busy 2 h, "show window" |
| Telegram bot (on the PC) | secret | read, act, chat | sends digests; a reply to a question message calls `answer`; never `decide`: approvals deep-link to Atlas |
| Atlas voice | phone | assistant preset | "approve the mug listing": reads the tldr and risk, then Face ID signs with `seen` |
| Home Assistant | secret | read | SSE → `deadline_risk` turns a lamp orange, `needs_you` urgent blinks it |
| Nightly usage export | secret | read | `GET /usage` into a CSV |
| A calendar → busy mode bridge | secret with relaxed `PUT /busy` | settings (busy only) | the warning says an agent could silence notifications too |
| A two-device spend | PC script (key) + phone | spend / decide | the script raises a budget → `awaiting_confirm` → the phone confirms |

## 7. Full-parity mobile client (future, design only)

The user's goal: *"a mobile app for orchestrator that syncs everything exactly… every
feature the desktop has, all my workspaces, and every message back and forth is exactly the
same on my pc and my phone."* Nothing in this section gets built until the user says go.
The API phases (§8) are designed so that the app needs **no further API change**.

### 7.1 What the API guarantees

| # | Guarantee | Where |
|---|---|---|
| G1 | **Every window op is an API op** with a scope, except the short window-only list (§2.5). A test fails the build when a new IPC op has no route (§3.9). | §3, §3.9 |
| G2 | **One ordered log.** The window and every client are fed from the same event log, with a gap-free `seq`. | §3.10 |
| G3 | **Nothing missed after a reconnect.** Replay from any `seq` in the last 30 days, with no gap and no duplicate. `prev` reveals any gap. Anything older gets `resync` plus snapshots stamped with their `seq`. | §3.10, §1.6 |
| G4 | **Full history.** Every message of every thread in every workspace the client may see, with cursor pagination and the same ids and order as the window. | §7.2 |
| G5 | **Live both ways.** A phone send appears in the PC window as it's accepted, a PC send appears on the phone, and agent output streams to both (`turn_delta`). | §7.3 |
| G6 | **Attachments and images**, resumable both ways and checked by SHA-256. | §7.4 |
| G7 | **Safe offline behaviour.** Sends are idempotent (`client_msg_id`). Decisions are never queued offline: they're signed fresh against the current `seen`. | §1.6, §7.5 |
| G8 | **Reachable off the LAN** with end-to-end encryption, through Atlas or Tailscale. | §6.5 |

### 7.2 History and transcripts

- **Message identity:** `(ws, thread, ts)`, the key the window and `edit` already use, exposed
  as `id = "<thread>@<ts>"`. Edits are `message_edited {id, rev}`. The message's `rev`
  changes and its id doesn't.
- `GET /workspaces/{ws}/threads/{t}/messages?before=&after=&limit=` pages either way, so the
  phone can load the newest first and scroll back.
- `GET …/threads/{t}/transcript` streams a whole thread as JSONL: every message, tool call
  summary, question and answer, and decision link, exactly as the window renders them.
- **Threads that are closed or resolved** stay readable. Deleted threads disappear from both
  window and phone (`thread_deleted`), because parity includes deletions.
- **Claude Code tool-permission prompts** shown in the chat (allow or deny a tool) are part
  of the window, so they're in the API too, as
  `POST /workspaces/{ws}/threads/{t}/tool-prompts/{id}` with scope `decide` and a signature
  (`seen` = the prompt's hash). Letting an agent run a tool is an approval.
- Per-client **read markers** (`PUT /me/read-markers {thread: ts}`) let the phone and PC
  agree on unread counts if the user wants that. Off by default, because the window has no
  notion of "read" today.

### 7.3 Live both ways

- **Phone → PC:** `POST …/messages {text, client_msg_id}` goes into the core `send` →
  `message_created {origin: "client:<fp>"}` → the window renders it from the log, exactly as
  a typed message, and the agent turn starts.
- **PC → phone:** a window send writes the same event with `origin: "window"`. Agent replies
  arrive as `turn_started`, then `turn_delta`… then `message_created`.
- **Not synced:** unsent drafts and scroll position. That's local UI state. Draft sync could
  be a later feature-gated event.

### 7.4 Attachments and images

- **Content-addressed:** `GET /blobs/{sha256}?size=thumb|full` with `Range` support. A blob
  is served only when it's referenced by a message, queue item or Needs you entry in a
  workspace the client may read. **v1 never serves by path** (unlike the internal `/file`
  route).
- **Upload:** `POST /uploads {name, size, sha256}` → `{id, offset}`, then
  `PUT /uploads/{id}?offset=` in 256 KiB chunks, with at most 8 MiB past the last ack. Resume
  after any reconnect by asking for the offset. The server writes `.part` and renames it
  only when the SHA-256 matches. Partials are kept 24 h (design 13 §11.2–11.6).
- Then send the message with `attachments: [sha256]`. The window shows it like a drag-in.
- Images get the 512 px JPEG thumbnail the feed already makes.

### 7.5 Offline and conflicts

- The phone caches by `seq`, and its view is always "the log up to seq N", so there are no
  merge conflicts. The PC is the only writer.
- Queued sends carry `client_msg_id` and are deduped (§1.6). Answers to questions that were
  answered elsewhere meanwhile get `409 already_answered`.
- Intents expire after 120 s, so an approval made while offline is never sent later. The app
  shows "reconnect to decide", then re-signs against the current `payload_hash`
  (`stale_view` if it changed).

### 7.6 What "every feature" can't honestly include

These stay on the PC: enrolling clients and widening scopes; turning on phone decisions;
the Anthropic API key; setup and login; and opening files in the editor or Explorer. That's
§2.5, and the reason is the agent threat model, not effort. The app can show them as
"do this on your PC" with a button that brings the window to the front (`POST /app/show`).

### 7.7 Separate app, or inside Atlas?

| | Built into Atlas's iPhone app | A separate Orchestrator app |
|---|---|---|
| Pairing, keys, Face ID | reuse Atlas's red-teamed Secure Enclave and Face ID code (design 13 §5b) | write again |
| Off-LAN path | Atlas's direct link already exists (design 15) | Tailscale, or build a front |
| Push when closed | Atlas's APNs already exists (design 13 §8) | needs its own APNs and a server, which Orchestrator doesn't have and doesn't want (no outbound) |
| App Store / TestFlight | already set up | new listing |
| Conflicts with Atlas's own rules | design 14 §6 "Not doing: multi-device sync"; design 13 "no image message type" (the eyes rule); one session per device. All three need explicit exceptions scoped to the Orchestrator tab. | none |
| Coupling | the Orchestrator tab ships on Atlas's schedule, and a bug in it is inside Atlas's trust boundary | independent |
| Others can use it | no (it's personal) | yes |

**Recommendation: build it into Atlas** as its own tab, in its own module. It should speak
the v1 session channel *end to end with Orchestrator*, with Atlas only carrying bytes (§6.5
option 1), and it should keep a separate key pair from Atlas's approve key, paired through
Orchestrator's QR. Then Atlas can't read or forge Orchestrator traffic, Atlas's rules stay
intact outside the tab, and the tab can be lifted into a standalone app later with no API
change. This fits the Atlas Remote desktop work too: Remote is screen control, and this is
data parity. The two are complementary and share the transport.

### 7.8 Which phase makes parity possible

| After | The phone app could… |
|---|---|
| P1 | read everything, with full history and replay from `seq` (on the PC only, through the SDK) |
| P2 | chat both ways live, act on Needs you, and send and receive attachments |
| P3 | decide, spend and change settings with Face ID |
| P4 | do everything the window does except §2.5: **API parity is complete here** |
| P5 | reach it from the phone off the PC: **the session channel, plus the Atlas stream or Tailscale. Phone parity is possible from here.** |

## 8. Phased build plan

Each phase is one release, built after 0.6.8 ships and this design is reviewed. Each one
ships on its own, keeps `/api/business/*` byte-identical, updates orchestrator-api.md and
the CHANGELOG in the same release, and can be reviewed alone. No phase touches the phone
app.

**Code layout** (new, so that `web.rs` stays clean for the existing tests):
- `src/api/mod.rs`: the router mounted at `/api/v1`.
- `src/api/routes.rs`: `ROUTES`.
- `src/api/auth.rs`: request and intent checks, and `ClientProof`.
- `src/api/clients.rs`: the registry and migration.
- `src/api/log.rs`: the event log.
- `src/api/session.rs` (P5).
- `src/api/webhooks.rs` (P4).
- **UI:** a Settings → Clients pane, the capture-excluded QR window, and confirm cards.

### P1: 0.7.0, clients, pairing and read-only v1

- **Build:**
  - the client registry, with phones migrated into it;
  - the host key (TPM via CNG; a software fallback flagged in the UI);
  - QR pairing (§1.3, without the Hello-signed Allow yet) and paste pairing for read-only
    clients;
  - revoke;
  - signed HTTP with the read key and HMAC (§1.5);
  - the nonce LRU plus the start + 1 s rule (§1.6);
  - `ROUTES`, with all `GET` routes in §3;
  - **the durable event log**, with the window's hub fed from it, and SSE with
    `since`/`Last-Event-ID`, `prev`, `resync` and seq-stamped snapshots;
  - messages, pagination and transcripts;
  - `GET /blobs`;
  - errors and rate limits;
  - `openapi.json` (reads);
  - the `By`/`ClientProof` refactor and explicit `ws` on read paths;
  - a reference Python signer as a test fixture.
- **Tests:**
  - signing vectors (request, P-256 and HMAC), including label domain separation (no label
    is a prefix of another);
  - a high-S signature verifies, and nothing keys on signature bytes;
  - fingerprint vector `1V9TD-AWNFZ`;
  - pairing:
    - wrong `hk` → the client aborts;
    - a second device with a valid MAC → burned and "contested";
    - the same `(dev, keys)` twice → idempotent;
    - expiry at 180 s;
    - 5 offers per 10 minutes;
    - a relayed register (another transcript) → refused;
    - the QR window refuses to show when capture exclusion fails;
  - ts ±120 s; a nonce replay; a ts before start + 1 s; revoked and unknown clients;
  - `v1_refuses_agent_credentials` (all six forms, every route);
  - `v1_has_no_enrol_or_widen_route`, `no_agent_tool_mentions_clients`,
    `client_proof_is_built_only_in_auth`;
  - the IPC-op coverage test (§3.9), in warn mode until P4;
  - workspace isolation for routes, events and blobs;
  - phone migration keeps fingerprints and revocations;
  - startup flags a client with no `CLIENT_ENROLLED` audit line;
  - the event log:
    - replay from `seq` gives exactly the events since, in order;
    - concurrent writes during replay give no gap or duplicate;
    - `prev` is correct across hidden workspaces;
    - `resync` when too old;
    - the snapshot `seq` is consistent;
    - the window's hub output equals the log;
  - pagination stable under inserts;
  - 429 headers; the bad-signature lockout gives a heads-up;
  - the v1 snapshot equals the legacy snapshot;
  - every legacy `/api/business` and mcp.rs test passes untouched.

### P2: 0.7.1, safe and conversational writes (`stop`, `act`, `chat`) and uploads

- **Build:**
  - pauses on and the kill switch on;
  - thread stop;
  - Needs you actions, revise, files and inbox;
  - digest now, notify test and show window;
  - send, edit and answer with `client_msg_id`;
  - queued messages and a plain thread create;
  - `origin` on events and `turn_delta` streaming;
  - resumable uploads;
  - `If-Match`;
  - `tainted`.
- **Tests:**
  - each route against its scope;
  - a v1 pause gives `by: "user", via: "client:<fp>"`;
  - a v1 send equals a window send (`"you"`, attachments, the queue flag, a paused business
    workspace still runs it);
  - **a v1 send appears in the window's hub output with `origin`, and a window send appears
    on the client's stream**;
  - a duplicate `client_msg_id` gives `dup: true` and no second turn;
  - upload resume at an offset, a SHA-256 mismatch is refused, and partials are cleaned
    after 24 h;
  - `answer` unblocks ask_user, and a second answer gives `already_answered`;
  - Needs you `decision`/`manual` gives `use_queue_route`;
  - a nonce retry gets the first reply;
  - `If-Match` gives 412;
  - a `ROUTES` sweep shows nothing in P2 can resume, approve or spend.

### P3: 0.7.2, signed intent and confirms (`decide`, `spend`, `settings`)

- **Build:**
  - intent signatures with the sign key (§1.5) and the `seen` checks;
  - decisions (single, batch, low-risk) and tool prompts;
  - resume and the kill switch off;
  - configure, mix, gates, budget and lines;
  - settings, busy, digests, notifications, permissions and lesson scope;
  - schedules, notes and lessons;
  - xws;
  - relaxations;
  - the confirm flow (window card, a second client's signed confirm, expiry), with confirm
    buttons ignoring injected input;
  - the **Hello-signed Allow and confirms** (`"orch/v1 confirm|<action>\x00" …`);
  - the legacy decide, unpause and done rewired onto the same core.
- **Tests:**
  - `v1_sig_routes_refuse_hmac`; an intent made with the read key is refused;
  - `stale_view`, and the approval records the signed `seen`;
  - an item changed after approval is void;
  - a batch is all-or-nothing;
  - `careful` items and `force` need a confirm;
  - tightening is unsigned and loosening is signed, per route;
  - busy mode is unsigned only when relaxed; relaxation is refused on non-relaxable routes;
  - confirms: not your own; a second client can; expiry; not held by busy mode; injected
    clicks are ignored;
  - a Hello confirm signature over the wrong subject is refused;
  - the kill switch still holds a v1 approval;
  - legacy results and audit lines are identical to 0.6.8, and nonces are shared across
    both APIs.

### P4: 0.7.3, admin and webhooks (API parity complete)

- **Build:**
  - list, narrow and revoke clients;
  - vault set and remove;
  - update install;
  - thread delete;
  - orchestrator reset;
  - workspace import and close;
  - webhooks;
  - the IPC-op coverage test switched to **strict**.
- **Tests:**
  - every `admin` route needs sig and, where listed, a confirm;
  - no vault value in any reply, event, log line or webhook;
  - `PATCH /clients` only narrows, and a client can revoke itself;
  - Standard Webhooks vectors;
  - `include_text: false` strips text;
  - no redirects, and plain-http non-local URLs are refused;
  - backoff, and auto-disable with a heads-up;
  - no agent path creates or triggers a webhook;
  - update install checks the signed version and SHA-256;
  - **coverage: zero unmapped IPC ops**.

### P5: 0.7.4, session channel, SDKs and CLI (phone parity becomes possible)

- **Build:**
  - the WebSocket session channel (§1.5: handshake, frames, key update, close codes,
    features) with calls dispatched through `ROUTES`;
  - the Python and TS SDKs, and the `orch` CLI;
  - the Windows Hello two-key store;
  - the committed OpenAPI YAML;
  - examples (Stream Deck, Home Assistant, Telegram bot).
  - Off-PC transports (§6.5) each go behind their own ask_user, because they're
    outward-facing:
    - the tailnet or LAN listener on Orchestrator's side;
    - the Atlas stream, which is built and red-teamed on Atlas's side.
- **Tests:**
  - handshake vectors;
  - the client aborts on a bad host signature before sending `auth`;
  - an unknown client gets a normal-looking challenge (no oracle);
  - a frame gap, replay, reorder or bad tag closes the session;
  - key update at the limit;
  - 4409 on a second session;
  - backoff and jitter in the SDK;
  - a session call and the same HTTP call give identical results and audit lines;
  - the SDKs pass all vectors, and an end-to-end run against a scratch `ORCH_HOME`
    instance (pair via CDP `sendIpc`, read, send, sign a decision);
  - the CLI never reads the token;
  - the OpenAPI file matches;
  - Hello signing fails closed when the prompt is cancelled;
  - (listener) only `/api/v1/session` is served, and it's off on a fresh install.

## 9. Open questions for the user (later, not blocking P1)

1. Off-PC access (§6.5): through Atlas (recommended), Tailscale, or not at all for now?
2. The phone app (§7.7): inside Atlas (recommended) or separate? There's no need to decide
   until the API reaches P4.
3. Should `chat` from a non-Hello PC client be allowed at all? (Recommendation: yes, with
   the warning. The Telegram bot needs it.)
