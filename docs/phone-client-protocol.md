# Phone client protocol: the Orchestrator tab

> **Legacy wire prefix.** The legacy signing strings and `docs/api-vectors.json` vectors still use a fixed historical prefix constant (`PREFIX` in `src/phone.rs`). It is kept byte-for-byte for compatibility and is generalised in 0.7.3; treat it as an opaque legacy constant.

For the companion app's threads (orch-tab-plan, pc, ios-server, ios, the Mac session). Written
2026-11-29 from `docs/api-design.md` revision 3 and the shipped 0.7.1 code, and revised the
same day for the companion app's review (an external review) and the
user's tab decisions. It answers all 12 items of the review's Part 2.

This file is meant to be enough on its own. If it and `api-design.md` disagree, raise a
SERVER ask; if either disagrees with `docs/api-vectors.json`, **the vectors win**. The companion app
builds nothing for the tab until 0.7.2, 0.7.2b and 0.7.3 are done ("let's finish the api
before we make the app"), so this is the whole spec at once. It's frozen per release in §13.

## TL;DR

- **The path:** phone ⇄ the companion app's E2E channel ⇄ the companion app server (relay only) ⇄ the PC
  companion ⇄ `http://127.0.0.1:<port>/api/v1`. Orchestrator opens no other port.
- **Two keys, one pairing:** the companion's `read_key` (signs reads, stops, tidy-ups) and
  the phone's `orch_sign_key` (signs every "you" chat and every decision). The user compares
  one fingerprint and clicks Allow on the PC. **There's no chat key**: with one Face ID per
  tab session it isn't needed (§5).
- **Orchestrator is the authority.** The companion app carries bytes, verifies nothing, stores no chat
  history and holds no key that can decide.
- **The legacy feed and `biz.decide` go** once the tab is on v1 (§12).

## 1. Answers to the companion app's concerns (review Part 1)

| # | Answer |
|---|---|
| C1 | "You" adds exactly two things: the message runs in a paused business workspace, and the agent reads it as the user's words. Both now need an `orch_sign_key` signature, backed by the tab session's Face ID. In code, a "you" chat proof reaches only the chat functions, its signature verifies on no other route, no text is ever an approval, and answers refuse permission prompts, setting requests and alerts, with a test per verb. Clients can be marked **`chat_intent_only`** (§5.3). |
| C2 | Not needed: there's no chat key (dropped by the user's decision). Pairing stays the v1 bundle. |
| C3 | Fixed in 0.7.2: `decide` only for clients enrolled through the native Allow; phones enrolled under 0.7.1 pair again with Replace. |
| C4 | Fixed in 0.7.2: every event with a workspace carries `ws`. One stream serves all workspaces. |
| C5 | Fixed in 0.7.2: delta redaction is stateful per turn. |
| C6 | 0.7.2b: `turn_delta.part` marks message boundaries (§9). |
| C7 | 0.7.2b: every response is at most **768 KiB**; list routes take `max_bytes` (§7). |
| C8 | Confirmed (§11): +5 s stays; a resend of a succeeded intent returns the stored reply; `replayed_nonce` after a failure has no side effect; your reconnect burst fits. |
| C9 | Declined, with reasons: a host key on the PC would be usable by the same-user agent that runs the fake server, and a real agent can already write the same lure in its own thread. Instead: check `install_id` from `GET /api/v1`, check the port's owner process, render tainted text as data, and approve only from recomputed cards (§10). |
| C10 | Confirmed: v1 refuses the token everywhere; the legacy feed is unchanged until it's removed (§12). |
| C11 | `origin` and `tainted` on every message from 0.7.2b; the full field list is in §10; the control-character rule covers option labels and titles. |
| C12 | `dev` is 1–64 of `[A-Za-z0-9._-]`; `pop_s` is required exactly when `sign_key` is present; the window shows `sign_key`'s fingerprint. `client_enrolled` goes to every client for every enrolment: map it to the app's security event, as you planned. |

## 2. Enrolment (Part 2 item 5)

| Key | Where | Signs |
|---|---|---|
| `read_key` | the companion, DPAPI | `req` only |
| `orch_sign_key` (`sign_key`) | phone Secure Enclave, `.privateKeyUsage` + `.biometryCurrentSet`, `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`, no passcode fallback | every intent |

Both fresh and different; neither is the companion app's approve key or the legacy business key (which
is dropped, §12).

There are two ways to carry the line and the bundle: **QR** (from 0.7.3, the normal way for
the tab; `api-design.md` §1.3.1) and **paste** (0.7.1 on, kept as the fallback). The
bundle, the pops, the fingerprint and the Allow are the same for both.

1. On the PC: Orchestrator → Settings → Clients → **Pair a client**, a name, **Phone through
   the companion app**, and (from 0.7.3) Replace "<old phone>" or Add another. The pairing line is
   `orch-pair:v1:<install_id>:<challenge>` (`install_id` 26 Crockford chars, `challenge` 10;
   valid 10 minutes, one at a time; never on the hub, in a log or on disk).
   - **QR (0.7.3):** **Show QR code** opens a native window, excluded from screen capture,
     with that exact line as a QR (byte mode, ECC M, version ≤ 4). No host, port, PC name,
     expiry or fingerprint. Parse it with
     `^orch-pair:v1:[0-9A-HJKMNP-TV-Z]{26}:[0-9A-HJKMNP-TV-Z]{10}$`, ≤ 64 chars. **Show the
     code as text** paints the challenge alone as `ORCH-XXXX-XXXX-XX` (4-4-2, so it never looks like a
     `XXXXX-XXXXX` fingerprint) for the pair sheet's
     **Type a code** (Crockford-normalised; `ORCH-` optional). The code hides at the first
     answer, on minimise and on lock.
   - **Paste:** the window shows the line in the pairing view.
2. **QR:** your scanner sends `orch-pair:` codes only to the Orchestrator pair sheet, and the
   phone sends `{install_id, challenge}` to the companion over your E2E channel (for a typed
   code, `{challenge}`; the companion fills `install_id`, below). **Paste:** the companion
   gets the line (pasted, or from the clipboard on a click) and sends the challenge to the
   phone.
3. **The order of keys (the companion app's question 1: confirmed).** `pop_s` covers `lp(read_key)` and
   `lp(dev)`, and `pop_r` covers `lp(sign_key)`, so:
   1. scan (or typed code) → `orch.pair_begin` → the companion reads `install_id` from
      `GET /api/v1/pairing` (`{"install_id"}`, no auth) and refuses a scanned code whose
      `install_id` differs ("This code is from a different PC"), then makes a fresh
      `read_key`, picks `dev`, keeps both in memory for this attempt (saved with DPAPI
      only once a bundle exists, so an abandoned code leaves nothing on disk) and returns
      **`{install_id, read_key, dev}`** to the phone;
   2. the phone shows "Pair Orchestrator on <PC name from your the companion app pairing>?" and checks:
      for a scanned code, the returned `install_id` equals the scanned one (else it stops);
      for a typed code, it uses the returned one. `dev` is 1–64 of `[A-Za-z0-9._-]`, and
      `read_key` is a valid point different from its key. It makes `sign_key` and signs
      `pop_s` with Face ID over that `install_id`, the `challenge` it scanned or you typed,
      and that `read_key` and `dev`. It shows **its own** fingerprint ("Fingerprint: type
      this on your PC") and returns `{sign_key, pop_s}`;
   3. the companion signs `pop_r` and assembles `{"v":1,"dev","read_key","sign_key","pop_r","pop_s"}`,
      and **keeps those exact bytes** for every resend.

   Each `pop_x = ECDSA(key_x, "orch/v1 enroll-pop\0" ‖ lp(install_id) ‖ lp(challenge) ‖ lp(dev) ‖ lp(read_key) ‖ lp(sign_key))`.
   Keys are 65-byte X9.63 P-256 points in standard base64. `pop_s` is required exactly when
   `sign_key` is present. Unknown fields, equal keys, or a wrong or expired challenge refuse
   the bundle.
4. **How the bundle reaches the window (the companion app's question 2).** **QR:** the companion posts it
   to **`POST /api/v1/pairing`** `{"bundle": {…}}`, a loopback route that **needs no secret
   and grants nothing**: it only puts the bundle into the one live QR pairing, where it waits
   for the native typed-fingerprint Allow. Send no token, `Authorization` or `Orch-Intent`
   (they're refused). The pops are the proof that the poster had the code. A bundle whose
   pops verify is never refused for rate or load.
   - `202 {"state":"waiting"}`: held. **Resend the same bundle** every 3 s to poll:
     `{"state": "waiting" | "enrolled" | "cancelled" | "contested" | "expired"}` (an end
     state is kept 60 s, then `410`). Orchestrator recognises a resend by its `dev`,
     `read_key` and `sign_key`, not its bytes, so a re-signed bundle after a companion
     restart is still yours; send the kept bytes anyway.
   - `409 offer_contested`: a bundle with a different `dev`, `read_key` or `sign_key`
     reached the pairing; it's burned. Tell the user "Pairing cancelled: a second device
     used this code". **Never** make a second `read_key` (or `dev`) for the same code: it
     counts as a second device.
   - `410 offer_gone`: no pairing is waiting for this code (expired, used, wrong PC, a bad
     pop: one answer for all).
   - `503 busy` with `Retry-After: 1`: the route's two verify slots were taken (something
     is flooding it). Retry; it never locks you out.
   - `enrolled` comes with the new client's id, `200 {"state":"enrolled","client":"c_7Q2M9KX4"}`
     (ids are random, so this is the only way to learn it). Use it as `client=` in your first
     `Orch-Sig` request (§3). Only `enrolled` carries `client`; every other state and the
     `410` answers are unchanged. It's a plain response field, signed by nothing, so there's
     no new vector. When that first signed request authenticates, show "Paired". With
     Replace, that request is what retires the old client (step 7).

   **Paste:** the bundle is pasted back into the window. The route refuses a paste pairing
   and paste refuses a QR pairing.
5. **Fingerprint:** the first 50 bits of SHA-256 of `sign_key`'s X9.63 bytes, Crockford,
   `XXXXX-XXXXX` (vector `1V9TD-AWNFZ`, `api-vectors.json` → `fingerprint`). The phone
   computes it from its own key and never shows a value the server sent.
6. The user ticks scopes per workspace (`chat` never for `"*"`), keeps **Chat by intent
   only** ticked (default for this kind), and clicks **Allow** on the native dialog.
   **C3 rule (0.7.2):** `decide` can be granted only to a client whose enrolment used the
   native dialog; a phone paired under 0.7.1 must pair again, marked as replacing the old
   client. **QR rule (0.7.3):** a QR pairing enrols **only** through the native dialog with
   the typed fingerprint, whatever is ticked.
7. **Replace** (built in 0.7.3; until then pair a new client and revoke the old one in the
   window). It's chosen **on the PC**, in the pairing view, and named in the native Allow
   dialog; the phone doesn't choose it. The old client stays live until the new one's first
   authenticated request, then goes in one write, with `client_revoked` on its stream. A new
   client that never connects leaves the old one working, so **the phone and the companion
   keep the old `orch_sign_key` and `read_key` until that first request succeeds**, and
   delete them only then.
8. **Announce:** `client_enrolled {name, fp}` to every client. **Revoke:** `client_revoked`
   on the stream or any `401 revoked_client` → the companion drops the client's keys, push
   token and cached data, and the phone deletes its key.
9. **The decisions switch** (0.7.2b: every workspace kind; off by default; on only in the
   window). The pairing view offers a tick per workspace. Until it's on in a workspace, the
   phone can only read there (with `chat_intent_only`, "via" chat is refused too).

**Why a leaked QR gets nothing** (for your red team; `api-design.md` §1.3.1). Nothing enrols
unless the typed text matches the held key's fingerprint, and the user types what the phone
shows. The route is loopback-only, so the only off-PC posters are devices paired to the
user's the companion app (through the companion); a stranger with a photo can't post. **A poster with
the code that answers first is not burned automatically**: an agent can post within
milliseconds, before the phone scans, and the QR window then stops showing the code. The
window says "A device answered this code. Your phone should now show a fingerprint. If it
doesn't, Cancel.", and the phone has no fingerprint to show, so there is nothing honest to
type. The burn happens only when two different bundles arrive (either order). Your side
must keep it that way: keep and resend the same bundle, never a second key for one code;
show only the fingerprint the phone computed; and route `orch-pair:` codes to nothing but
this sheet.

### 2.1 If the phone is lost or stolen

Put this in the tab's Settings row, in these steps:
1. **At the PC:** Orchestrator → Settings → Clients → revoke the phone's v1 client. Until the
   legacy routes are removed, **also revoke its legacy phone pairing**: it's a separate
   client, and the v1 revoke doesn't touch it. In the companion app, revoke the phone device too.
2. **Away from the PC:** any other paired client with `stop` (a Stream Deck, a script, the
   companion) turns the phone switches off in each workspace (`PUT /workspaces/{ws}/phone
   {decide:false}`, and from 0.7.3 `{settings:false, spend:false}` plus the app-wide
   `PUT /phone`), turns the kill switch on and pauses workspaces. Only the window turns them
   back on.
3. **A session already unlocked** on the lost phone ends when it locks: leaving the tab, 15
   minutes without input, or the 30-minute cap.
4. **Afterwards:** pair the new phone (or the same phone after a biometric change voided its
   key) at the PC with **Replace**, and turn the switches back on in the window.

## 3. Request authentication (`req`) (Part 2 item 11, partly)

```
Authorization: Orch-Sig v=1,client=<id>,ts=<unix s>,nonce=<n>,sig=<b64 DER>
sig = ECDSA-P256-SHA256(read_key, "orch/v1 req\0" ‖ lp(install_id) ‖ lp(client) ‖ lp(METHOD)
                         ‖ lp(target) ‖ lp(sha256hex(body)) ‖ lp(ts) ‖ lp(nonce))
```

- `lp(x)` = u32 big-endian byte length, then the bytes. Labels end in `\0`.
- `target` = the path plus `?query` **exactly as sent**; forward it unchanged.
- The header appears once, fields in that order, no spaces. `client` `c_` + 6–16 of
  `[0-9A-Z]`; `ts` 1–12 digits; `nonce` 16–128 of `[A-Za-z0-9_-]`; `sig` ≤ 200 base64
  chars. DER; low-S not required; nothing keys on signature bytes.
- `GET /api/v1` returns `{version, server_time, install_id, client, grants}`. The companion
  refuses a server whose `install_id` isn't the one it paired with (0.7.2b adds
  `install_id`).
- **Vectors:** `api-vectors.json` → `v1` (two `req` with `string_hex`, one `enroll-pop`),
  test key in `test_key`; reference signer `tests/ref_signer.py`.

## 4. Intents (Part 2 items 4 and 8)

```
Orch-Intent: v=1,kind=<kind>,client=<id>,ts=<unix s>,nonce=<n>,sig=<b64 DER>
```

No `Authorization` header on an intent: the intent is the authentication, signed by
`sign_key`. The server rebuilds the string from the body's typed fields and the **current**
state. The phone builds it from fields it **showed**, never from a server string.

String: `"orch/v1 <label>\0" ‖ lp(install_id) ‖ lp(client)`, the fields below, then
`lp(ts) ‖ lp(nonce)`. Encodings: integers decimal ASCII, no sign or leading zeros; hashes 64
lowercase hex; text and ids UTF-8 exactly as sent; booleans `0`/`1`; an absent optional value
is the empty string; a hash of empty text is `sha256hex("")`.

| Kind (label) | Route (route_id, §6) | Fields after `lp(client)` | `stale_view` when | Release |
|---|---|---|---|---|
| `decide` | `POST /workspaces/{ws}/queue/{item}/decision` | `lp(ws) lp(item_id) lp(decision ∈ approve, reject) lp(revision) lp(payload_hash) lp(sha256hex(reason))` | the item's (or revision's) current hash differs | 0.7.2 |
| `batch` | `POST /workspaces/{ws}/queue/decisions` | `lp(ws) lp(count)`, then per item **in body order**: `lp(item_id) lp(decision) lp(payload_hash) lp(sha256hex(reason))` | any item's hash differs (all-or-nothing) | 0.7.2 |
| `control` | `PUT /workspaces/{ws}/pauses/{target}`; `PUT /kill-switch` `{on:true}` (`kill_on`) | `lp(ws) lp(action ∈ pause, unpause, kill_on) lp(target ∈ outbound, workspace)` | — | 0.7.2 |
| `revise` | `POST /workspaces/{ws}/queue/{item}/revisions` | `lp(ws) lp(item_id) lp(base payload_hash) lp(sha256hex(new payload))` | the base hash differs | 0.7.2 |
| `done` | `POST /workspaces/{ws}/queue/{item}/done` | `lp(ws) lp(item_id) lp(files_hash)` | the files differ | 0.7.2 |
| `inbox` | `POST /workspaces/{ws}/inbox` | `lp(ws) lp(name) lp(sha256hex(data))` | — | 0.7.2 |
| `need` | `POST /workspaces/{ws}/needs/{id}/{action}` and `…/answer` (alert entries) | `lp(ws) lp(entry_id) lp(entry_kind) lp(sha256hex(title "\n" tldr "\n" why)) lp(action) lp(sha256hex(params))` | the entry text or kind differs | 0.7.2 |
| `resolve` | `POST /workspaces/{ws}/threads/{t}/resolve` | `lp(ws) lp(thread) lp(resolved) lp(sha256hex(note))` | — | 0.7.2 |
| `chat` ("you" send) | `POST /workspaces/{ws}/threads/{t}/messages` | `lp(ws) lp(thread) lp(turn_id) lp(sha256hex(text)) lp(sha256hex(attachment sha256s joined by "\n")) lp(queue)` | — | 0.7.2 |
| `revoke` | `DELETE /clients/me` | nothing | — | 0.7.2 |
| `permission` | `POST /workspaces/{ws}/questions/{id}/permission` | `lp(ws) lp(prompt_id) lp(thread) lp(tool) lp(sha256hex(input)) lp(choice ∈ allow, deny) lp(sha256hex(reason))` | the stored preview differs (the body's `input_hash`) | 0.7.2b |
| `kill_all` (`kill-all`) | `PUT /kill-switch` `{on:false, resumes_hash}` | `lp(sha256hex(resuming ws ids, sorted, joined by "\n"))` | the resuming set differs (the body's `resumes_hash`) | 0.7.2b |
| `chat_op` (`chat-op`) | edit, answer, Needs you answer, new thread, handoff (§5.2) | `lp(ws) lp(op) lp(thread) lp(ref) lp(subject) lp(sha256hex(text))` | the question or entry text differs (`stale_view`), or the `thread_epoch` differs (`epoch_changed`); the body's `subject` | 0.7.2b |
| `setting` | `PUT /settings/{op}`, `PUT /workspaces/{ws}/settings/{op}` | `lp(ws or "*") lp(op) lp(target) lp(old fields_hash) lp(new fields_hash)` | the current fields differ | 0.7.3 |
| `spend` | the same routes, spend ops | the same, under its own label | the same | 0.7.3 |
| `setreq` | `POST /workspaces/{ws}/setting-requests/{id}/answer` | `lp(ws) lp(request_id) lp(op) lp(target) lp(old fields_hash) lp(new fields_hash) lp(decision ∈ approve, reject)` (`ws` is the route's, also for an app-wide op; `target` is the stored request's) | the same | 0.7.3 |

Canonical `need` params: snooze `until` (unix s), step `step`, stuck `step "\n" text`,
done and dismiss `text` (the note), answer the `answers` JSON exactly as sent, else empty.
The `need` body is `{entry_kind, entry_hash, until?, step?, text?, answers?}`. For
`control` on `PUT /kill-switch {on:true}`, `ws` is `*` for `scope:"all"`, else empty.
**The 0.7.2 shapes as shipped are in `orchestrator-api.md`'s v1 section; where they differ
from this file, they win.** Each route takes exactly one kind; any other kind gives
`401 bad_signature`. **There are two exceptions, and in both the server picks the kind,
never the header.** On `PUT /kill-switch` the body picks it: `{on:true}` takes only
`control`, `{on:false}` only `kill_all`. On `POST …/needs/{id}/answer` the **stored entry**
picks it: an alert entry takes only `need`, any other entry only `chat_op` (op
`need_answer`). The other pairing is `401 bad_signature`, and nothing happens.

**The phone's view travels in the body (0.7.2b).** Every hash or epoch you sign over what
the user saw also goes in the body: `payload_hash`, `files_hash`, `entry_hash` (0.7.2) and
`input_hash` (permission), `resumes_hash` (kill_all) and `subject` (chat_op `edit`, `answer`,
`need_answer`). The server checks the signature over the body's value, then compares it
with its state: a mismatch is `409 stale_view` (`epoch_changed` for an epoch), nothing runs,
the nonce isn't used up and it doesn't count toward `suspect`. A body value your signature
doesn't cover is `401 bad_signature`.

**Hash recipes the phone recomputes:**
- **`payload_hash`** (recipe in `orchestrator-api.md`, "Recomputing `payload_hash`"; six
  vectors in `api-vectors.json` → `payload_hash`): SHA-256 over `part(type) part(line)
  part(payload) part(who_executes)`, where `part` is a u64 little-endian length then the
  bytes; then for `hash_v ≥ 2` the bytes `v2`, `part(summary) part(risk)` and one byte
  `urgent`; for `hash_v ≥ 3` the bytes `v3` and `part(tldr)`; for `hash_v ≥ 4` (0.7.3) the
  bytes `v4`; then, if there's a command or secrets, `command`, `part(command)` and the
  secrets joined by `,`; then per attachment `part(name)` (the file name, as served; before
  `hash_v` 4 it was the PC path) and the raw 32-byte SHA-256 of its bytes (or `<missing>`).
  Keep every hashed field exactly as sent, including `command`, `secrets` and attachment
  names. **Refuse to sign on a mismatch.** Vectors 7–9 are `hash_v` 4.
- **`hash_v` rules:** `hash_v` 1 isn't signable over v1 (`409 old_hash_version`: decide it on
  the PC); it doesn't cover `summary`, `risk`, `urgent` or `tldr`. For `hash_v` 2 show
  `summary`, `risk` and `urgent` but **no `tldr`** (not covered). `hash_v` 3 covers `tldr`:
  show it. New items are `hash_v` 4 from 0.7.3. A `hash_v` 2 or 3 item **with attachments**
  isn't signable over v1 either (`409 old_hash_version`): its hash covers PC paths, which v1
  doesn't serve.
- **`files_hash`:** vectors in `api-vectors.json` → `files_hash`.
- **Entry text, prompt input, reason, note, text:** SHA-256 of the raw UTF-8 the phone showed.
  No normalisation.
- **Attachment join (`chat`):** each attachment's lowercase hex SHA-256, in body order,
  joined by `\n` (no trailing newline), then hashed.
- **`fields_hash` (0.7.3):** `sha256hex(lp(f1) ‖ … ‖ lp(fn))` in the op's fixed order;
  money integer cents, percentages integer percent; free text is its raw UTF-8 (newlines
  included) inside `lp()`; a list is one field holding `lp(count)` then `lp(element)` for
  each element.
- **`chat_op` `subject`** (sent in the body as `subject`, except for `thread_create` and
  `handoff`, whose subject is empty): `edit` → the thread's `thread_epoch`; `answer` → `question_hash`,
  built from the typed fields the phone decoded and shows (never the raw response bytes):
  `sha256hex(lp(count) ‖` per question `lp(header) ‖ lp(question) ‖ lp(multi_select) ‖
  lp(option count) ‖` per option `lp(label) ‖ lp(description))`. Counts are decimal,
  `multi_select` is `0`/`1` (empty if the question has none), an absent header or description
  is empty, text is raw UTF-8. Vectors: non-ASCII text, a `\n` in a label, an empty
  description. `need_answer` →
  `sha256hex(title "\n" tldr "\n" why)`; otherwise empty. `GET …/questions` and
  `GET …/needs` serve every hashed field whole (never clipped like event text); an entry
  whose hashed text is over 512 KiB is listed `too_long_for_phone: true` and refuses every
  intent (`409 too_long_for_phone`: answer it on the PC). A question with a field that
  isn't text (or no `question` or option `label`) is `403 window_only`; JSON `null` counts
  as absent.

**Vectors:** every kind gets vectors in `api-vectors.json` in the release that ships it,
including one with non-ASCII text, one with an empty optional field and one with `\n` in
text, plus the need entry-text hash, `answers` params, batch order, the attachment join,
each `chat_op` `subject`, and (0.7.3) a `setreq` pair with equal `fields_hash` but different
targets.
Copy them unchanged into `OrchVectorTests`; a failing vector is a wire mismatch to report.

## 5. "You" semantics and the Face ID session (Part 2 item 10)

### 5.1 One Face ID per tab session (the user's decision)

- Face ID unlocks the tab. The tab evaluates one `LAContext` and passes it as
  `kSecUseAuthenticationContext` to every `orch_sign_key` signature, so nothing prompts again
  while it's unlocked. It `invalidate()`s the context:
  - when the user **leaves the tab**, for another the companion app tab or out of the app;
  - after **15 minutes with no user input** in the tab (streaming replies and events aren't
    input);
  - **30 minutes after unlock**, even in continuous use (the session cap, the user's
    decision): Face ID again;
  - on unpair and on `401 revoked_client`.
- **This overrides red-team M3** (a fresh `LAContext` per signature, reuse 0), by the user's
  decision.
- **One tap per signature.** Each intent is signed only from the user's tap on that intent's
  own control in the tab (Approve or Reject on the card, Send, Allow or Deny, the batch
  card's button). Nothing signs on load, on an event or on a timer.
- **The context belongs to the tab and to `orch_sign_key` only.** Never stored, never passed
  to another key, module or process.
- **Nothing outside the tab signs.** The companion app's assistant and model, Siri and App Intents,
  Shortcuts, notification actions, widgets, Live Activities, deep links and URL schemes can
  only open the tab on the right screen. Test it: no entry point but a tab control reaches
  the signer.
- **The Share extension** is its own process and can't use the session: it asks Face ID
  (a fresh `LAContext`) every time.
- **A5's red team** tries silent signing from every entry point above.
- **The API doesn't know or care.** Every intent still has its own signature, nonce and ts,
  and the tab still shows each item and recomputes its hash before signing.
- **The honest cost:** anyone holding the phone while the tab is unlocked can approve,
  resume, clear the kill switch, answer permission prompts, chat as the user (in paused
  workspaces too) and, from 0.7.3, change settings and spending, until the tab locks. Say so
  in the tab's Settings row, with the lost-phone steps (§2.1). Nothing on the PC or the companion app
  server can sign.

### 5.2 What "you" is

All phone chat is "you": a `chat` intent for sends and a `chat_op` intent for the rest,
signed with `orch_sign_key` inside the session. That needs `chat` **and** `decide` in the
workspace (enforced for `chat` too from 0.7.2b), and the decisions switch on, which from 0.7.2b exists in **every** workspace kind
(off by default, turned on in the window). Without it, the tab can only chat "via" through
the companion (and only if the client isn't `chat_intent_only`).

| `chat_op` op | Route | `ref` | `subject` | `text` |
|---|---|---|---|---|
| `edit` | `PATCH /workspaces/{ws}/threads/{t}/messages/{mid}` (own last message) | the `mid` | `thread_epoch` | the new text |
| `answer` | `POST /workspaces/{ws}/questions/{id}/answer` (ordinary questions only) | the question id | `question_hash` (§4) | the `answers` JSON as sent |
| `need_answer` | `POST /workspaces/{ws}/needs/{id}/answer` (non-alert entries with no `questions`; one with questions gives `409 use_questions_route`: use `answer` on `/questions/{id}/answer`, same id) | the entry id | hash of `title "\n" tldr "\n" why` | the `answers` JSON as sent |
| `thread_create` | `POST /workspaces/{ws}/threads` (`thread` field empty) | `name "\n" backend "\n" model "\n" effort` | empty | the task |
| `handoff` | `POST /workspaces/{ws}/threads/{t}/handoff` | empty | empty | empty |

- **"You" adds two things:** it runs in a paused business workspace, and the agent reads it
  as the user's words (`origin: "you"`, no "(via …)").
- **A paused workspace:** a "you" message runs there; the session's Face ID is what the
  user's decision requires. A "via" message is held (`held: true`).
- **"You" chat can never** approve, reject, revise, unpause, clear the kill switch, answer a
  permission prompt or a setting request, act on an alert, resolve, or widen anything. "Yes,
  send it" in chat is never an approval: only a `decide` intent on the item's own card is.
  Orchestrator enforces this in code and tests it per verb.

### 5.3 Chat by intent only

Pair the companion's client with **`chat_intent_only`** (the default for "Phone through
The companion app"). Then every request-auth chat write from it answers `401 intent_required`, so neither
an agent holding `read_key` nor a compromised the companion app server can chat as the client. Uploads
and deleting the client's own queued messages still use `read_key`.

## 6. Routes (Part 2 item 1)

`route_id` = `METHOD path-template`, exactly as written. The companion proxies only these;
`orch.req {route_id, params, query, body?}` fills the template; anything else is refused at
the companion. Base `/api/v1`. Every body is `deny_unknown_fields`. **Request cap** 64 KiB
unless noted; GET and DELETE take no body. **Response cap** 768 KiB on every route from
0.7.2b (§7). Errors every route can return are in §8; the column lists the route's own.

**Auth:** `req` = `read_key`; `intent:<kind>` = `orch_sign_key`; `both` = `req` gives
"via", the intent gives "you". **Scope** is per workspace (`"*"` where noted).

| route_id | Scope · auth | Body → response | Route errors | Rel. |
|---|---|---|---|---|
| `GET /` | any · req | → `{version, server_time, install_id, client, grants}` | — | 0.7.1 (`install_id` 0.7.2b) |
| `GET /me` | any · req | → the client's own record (no keys) | — | 0.7.1 |
| `DELETE /clients/me` | any · req (no `sign_key`) / intent:revoke | — | `intent_required` | 0.7.1/0.7.2 |
| `GET /workspaces` | status · req | → the granted workspaces | — | 0.7.1 |
| `GET /workspaces/{ws}/status` | status · req | → counts, paused, busy, needs count, urgent count, minutes, usage % | `no_workspace` | 0.7.1 |
| `GET /workspaces/{ws}/snapshot` | read · req | → the business snapshot, `rev`, ETag; 304 | `no_workspace` | 0.7.1 |
| `GET /workspaces/{ws}/state` | read · req | → threads, queue summary, needs, pauses, lines, `rev` (lists capped, `<list>_more`) | `no_workspace` | 0.7.1 |
| `GET /search?q=&ws=` | read · req | → `{data, next_cursor}` | `bad_request` | 0.7.1 |
| `GET /workspaces/{ws}/threads` | read · req | → `{data:[thread], next_cursor}` | `no_workspace` | 0.7.1 |
| `GET /workspaces/{ws}/threads/{t}` | read · req | → thread, with `plan` from 0.7.2b | `no_thread` | 0.7.1 |
| `GET /workspaces/{ws}/threads/{t}/messages?after=&before=&limit=&epoch=&max_bytes=` | read · req | → `{data:[message], next_cursor}` | `no_thread`, `epoch_changed`, `bad_cursor` | 0.7.1 (`max_bytes` 0.7.2b) |
| `GET /workspaces/{ws}/threads/{t}/messages/{mid}/text?offset=` | read · req | → `{text, offset, more}` (≤ 512 KiB) | `no_item` | 0.7.2b |
| `POST /workspaces/{ws}/threads/{t}/messages` | chat · both (`chat`) | `{text, turn_id, attachments?, queue?}` → `{dup, turn_id, mid, held, delivery}` | `no_thread`, `workspace_paused` (via), `intent_required` (intent-only clients) | 0.7.1/0.7.2 |
| `PATCH /workspaces/{ws}/threads/{t}/messages/{mid}` | chat · req / intent:chat_op | `{text}` (chat_op: `{text, subject}`, your own "you" messages only) → `{ok, mid, stopped, held}` | `not_latest`, `no_item` | 0.7.1/0.7.2b |
| `POST /workspaces/{ws}/threads` | chat · req / intent:chat_op | `{name, task?, backend?, model?, effort?}` → thread | `conflict`, `bad_request` (a non-empty `backend`, `model` or `effort` until model choice ships) | 0.7.1 (model 0.7.2b) |
| `POST /workspaces/{ws}/threads/{t}/stop` | stop · req | `{}` → `{ok}` | `no_thread` | 0.7.1 |
| `POST /workspaces/{ws}/threads/{t}/handoff` | chat · req / intent:chat_op | `{}` → `{ok}` | `workspace_paused` (request auth only; a `chat_op` handoff runs while paused) | 0.7.2b |
| `POST /workspaces/{ws}/threads/{t}/resolve` | decide · intent:resolve | `{resolved, note}` | — | 0.7.2 |
| `GET /workspaces/{ws}/threads/{t}/queued` | read · req | → `{data, next_cursor}` | — | 0.7.1 |
| `POST /workspaces/{ws}/threads/{t}/queued/{id}/now` | chat · req | `{}` | `not_found`, `workspace_paused` | 0.7.1 |
| `DELETE /workspaces/{ws}/threads/{t}/queued/{id}` · `DELETE /workspaces/{ws}/threads/{t}/queued` | chat · req | — | `not_found` | 0.7.1 |
| `GET /workspaces/{ws}/threads/{t}/media/{id}?size=thumb\|full&epoch=` | read · req | → bytes (`full` by default); `full` is one `Range` of ≤ 768 KiB (206; no `Range` = the first 768 KiB), `ETag` = SHA-256; SVG as an attachment | `no_media`, `no_thumbnail`, `too_large`, `bad_range` (416), `epoch_changed` | 0.7.2b |
| `POST /workspaces/{ws}/threads/{t}/media` | chat · req (cap 35 MiB) | `{name, data}` → `{id, sha256, size}` | `too_large`, `rate_limited`, `bad_request` | 0.7.2b |
| `GET /workspaces/{ws}/models` | read · req | → `{backends:[{id, models, efforts}], default}` | — | 0.7.2b |
| `GET /workspaces/{ws}/questions` | read · req | → `{data, next_cursor}` (permission prompts from 0.7.2b) | — | 0.7.1 |
| `POST /workspaces/{ws}/questions/{id}/answer` | chat · req / intent:chat_op | `{answers}` (chat_op: `{answers, subject}`) | `already_answered`, `window_only` | 0.7.1/0.7.2b |
| `POST /workspaces/{ws}/questions/{id}/permission` | decide · intent:permission | `{choice, reason?, input_hash}` | `already_answered`, `too_long_for_phone` | 0.7.2b |
| `GET /needs` · `GET /workspaces/{ws}/needs` | read · req | → `{data, next_cursor}` | — | 0.7.1 |
| `POST /workspaces/{ws}/needs/{id}/answer` | chat · req / intent:need (alerts only) / intent:chat_op (non-alert only; the entry picks) | `{answers}` (chat_op: `{answers, subject}`) | `use_queue_route`, `window_only`, `intent_required` | 0.7.1/0.7.2 |
| `POST /workspaces/{ws}/needs/{id}/{action}` (`pin`, `unpin`, `step`, `snooze`, `unsnooze`, `done`, `dismiss`) | act · req / intent:need (alerts) | `{until?, step?, text?}` | `no_need`, `use_queue_route`, `intent_required` | 0.7.1/0.7.2 |
| `GET /workspaces/{ws}/queue?status=&cursor=` · `GET /workspaces/{ws}/queue/{item}` | read · req | → items (ETag = `payload_hash`; `too_large` flag) | `no_item` | 0.7.1 |
| `GET /workspaces/{ws}/queue/{item}/attachments/{name}?size=thumb\|full` | read · req | → bytes (`full` in ranges as for media, from 0.7.2b) | `no_attachment`, `no_thumbnail`, `too_large`, `bad_range` (416) | 0.7.1 |
| `POST /workspaces/{ws}/queue/{item}/files` | act · req (cap 32 MiB) | the file | `no_item`, `not_pending` | 0.7.1 |
| `POST /workspaces/{ws}/queue/{item}/decision` | decide · intent:decide | `{decision, reason?, revision?, payload_hash}` | `not_pending`, `capacity_failed`, `foreign_revision`, `decide_failed`, `old_hash_version`, `reason_required`, `too_long_for_phone` | 0.7.2 |
| `POST /workspaces/{ws}/queue/decisions` | decide · intent:batch | `{items:[{item_id, decision, payload_hash, reason?}]}` (≤ 50) | as above | 0.7.2 |
| `POST /workspaces/{ws}/queue/{item}/revisions` | decide · intent:revise | `{base_hash, payload}` | `not_pending`, `too_long_for_phone` | 0.7.2 |
| `POST /workspaces/{ws}/queue/{item}/done` | decide · intent:done | `{files_hash}` | `not_pending`, `too_long_for_phone` | 0.7.2 |
| `POST /workspaces/{ws}/inbox` | decide · intent:inbox (cap 35 MiB) | `{name, data}` | `too_large`, `rate_limited` | 0.7.2 |
| `GET /workspaces/{ws}/pauses` | status · req | → `{outbound, workspace, by, via, rev}` | — | 0.7.1 |
| `PUT /workspaces/{ws}/pauses/{target}` | stop (on) · req or intent:control; decide (off) · intent:control | `{paused}` | `intent_required` (off by req) | 0.7.1/0.7.2 |
| `GET /kill-switch` | status on `"*"` · req | → `{on, by, via, resumes:[{ws, name}]}` | — | 0.7.2b |
| `PUT /kill-switch` | `{on:true, scope?}`: stop · req or intent:control (`kill_on`); `{on:false, resumes_hash}`: decide on `"*"` · intent:kill_all. The body picks the kind | | `missing_scope`, `bad_signature` (wrong kind for the body) | 0.7.1/0.7.2/0.7.2b |
| `PUT /workspaces/{ws}/phone` | stop · req | `{feed?:false, decide?:false, settings?:false, spend?:false}` | `window_only` (any `true`) | 0.7.1 (more 0.7.3) |
| `PUT /phone` | stop on `"*"` · req | `{settings?:false, spend?:false}` (the app-wide switches) | `window_only` (any `true`) | 0.7.3 |
| `GET /usage` | status/read · req | → usage | — | 0.7.1 |
| `GET /workspaces/{ws}/money` · `…/lines` · `…/budget` · `…/schedules` · `…/notes` · `GET /lessons` · `GET /settings` (`"*"`) | read · req | → views | — | 0.7.1 |
| `GET /busy` · `GET /workspaces/{ws}/digests` | status · req | → views | — | 0.7.1 |
| `POST /usage/refresh` (act on `"*"`) · `POST /workspaces/{ws}/digests/send-now` · `POST /workspaces/{ws}/notifications/test` · `POST /app/show` | act · req | `{}` | `rate_limited` (once a minute) | 0.7.1 |
| `GET /events?ws=&types=` | status · req | SSE (§9) | `too_many_streams` | 0.7.1 |
| `GET /settings/v1` (`"*"`) · `GET /workspaces/{ws}/settings/v1` | read · req | → each op's current fields | — | 0.7.3 |
| `PUT /settings/{op}` · `PUT /workspaces/{ws}/settings/{op}` | settings/spend · intent:setting / intent:spend | `{target?, fields}` | `settings_off`, `spend_off` | 0.7.3 |
| `GET /workspaces/{ws}/setting-requests` | read · req | → `{data, next_cursor}` | — | 0.7.3 |
| `POST /workspaces/{ws}/setting-requests/{id}/answer` | the op's scope · intent:setreq | `{decision, fields}` | `window_only`, `already_answered` | 0.7.3 |

**Notes and lessons (Brain v2).** The brief, rules, tuning and lessons now live in the Brain,
and Brain text has no HTTP path. `GET /workspaces/{ws}/notes` and `GET /lessons` keep their
keys so existing parsers work, but every text key is an empty string (`brief`, `rules`;
`lessons`, `dev_lessons`, `business_lessons`). Each body adds `"moved_to_brain": true` and
`"titles": [...]`: the titles only (sorted, saved secrets redacted, tainted) of the notes that
hold that text now, the workspace's for `notes` and the central dev and business lessons for
`lessons`. The lessons about the user are never listed. Read the text on the PC.

**Message object** (in `messages` and `message_created`): `mid`, `thread_epoch`, `kind`
(user, agent reply, media, notice …), `turn_id` where it applies, `text` (with
`text_clipped` from 0.7.2b), `origin` and a boolean `tainted` (0.7.2b, §10; every other
object carries `tainted` as a list of field names), `media: [{id, ext, size,
caption}]` (0.7.2b). v1 changes are additive only. Record exact fixtures from a scratch
instance for the demo transport.

**Window-only, never offered by the tab** (show "Show on PC", `POST /app/show`): pairing and
Clients (`client_enroll_*`, `phone_enroll_*`, `phone_revoke`), the permission **level**
(`permission`), cross-workspace rules (`xws`), workspace kind, turning any phone switch **on**,
`chat_intent_only` off, the vault, the API key, setup, import, close workspace, update,
`orch_reset`, `thread_delete`, copy, clipboard inbox, pop-out panes, `force` on a failed
capacity check, "Always allow", cross-workspace messages, and (until 0.7.3) every setting
and spend change. Your table test can check against this list.

## 7. Limits and charsets (Part 2 items 2 and 6)

| What | Limit |
|---|---|
| Request body | GET, DELETE: none · JSON 64 KiB · manual file 32 MiB · inbox and upload 35 MiB (25 MiB as base64) |
| **Response body** | **≤ 768 KiB, every route (0.7.2b).** List routes take `max_bytes` (16 KiB–768 KiB, default 768 KiB) and end at the last whole entry with `next_cursor` |
| Message text | served whole up to 256 KiB (and 512 KiB once JSON-escaped: control characters count six bytes); longer: `text_clipped: true` and `GET …/threads/{t}/messages/{mid}/text?offset=` in ≤ 512 KiB pieces (≤ 704 KiB escaped): `{mid, offset, text, next_offset, total}`, `offset` in bytes of the served text, moved forward to a char boundary |
| Other message fields | every string over 8,000 bytes clipped, `fields_clipped: true`; a message still over 640 KiB keeps only its core fields |
| A page | always holds at least its first entry, even one over `max_bytes`; `messages` pages by `after`/`before` and `more`, the other lists by `cursor` (an offset) |
| Needs you entry | too long for the phone (hashed text over 512 KiB, or the entry over 512 KiB as JSON): `too_long_for_phone: true`, strings over 8,000 bytes clipped with `fields_clipped: true` |
| `/state`, `/snapshot` lists | threads 200, pending 100, Needs you 100 (each of `open`, `snoozed`, `done_today`), lines 50; then entries leave the largest list until the body fits. A cut list has `<list>_more: true` in the object holding it (`threads_more`, `lines_more`, `queue.pending_more`, `needs.open_more`; snapshot: `pending_more`, `needs_you.open_more`). Every string is at most 8,000 bytes: a clipped entry says `fields_clipped: true` (fetch a queue item from `GET …/queue/{item}` before signing over it), and a clipped field outside the lists puts it on the body |
| Queue item | over 512 KiB as JSON (stored item): `too_large: true`, strings over 8,000 bytes clipped with `fields_clipped: true`; `decide`, `batch`, `revise` and `done` on it give `409 too_long_for_phone` (decide it on the PC) |
| Media, attachments (`full`) | files ≤ 200 MiB; ranges ≤ 768 KiB per response |
| Thumbnails | JPEG ≤ 512 px, images only |
| Inbox | 25 MiB a file, 100 MiB per client per day |
| Uploads | 25 MiB a file, 200 MiB per client per day, 50 unattached, kept 24 h |
| Attachments | 10 per message |
| Event text | 8,000 bytes per field: longer strings, at any depth, are clipped with `fields_clipped: true` on the event (an `item_created` item too large for the phone also says `too_large: true`, as in the list: fetch it before signing). A whole event's `data` ≤ 768 KiB; an event still over that is replaced by `resync`, never sent cut short |
| Task list | 50 items of 500 bytes |
| SSE | 4 streams per client, 32 in all, 24 h each, keep-alive comment every 15 s |
| Nonce caches | per key, 15-minute TTL, 4,096 entries; full → 429 (never for stops or intents) |
| Rate limits | §11 |

**Charsets.** Every id the server makes is from `[A-Za-z0-9_.-]`, so none has `/`, `?`, `%`,
`\0`, CR or LF, and none needs percent-encoding. Treat them as opaque. **One exception**
(released in 0.7.1, kept): a Needs you entry for a queue item has the id `queue:<item id>`
or `manual:<item id>`. `:` is allowed unencoded in a path segment, and `%3A` works the same
(path parameters are decoded; the signature covers the bytes as sent).

**No PC paths (0.7.2b).** No v1 body carries a filesystem path: `ws`/`workspace` are ids,
attachments of messages, Needs you entries and other objects are file names, and
`drop_dir`, `cwd` and `path` aren't served (fetch media by its id). **From 0.7.3 a queue
item's `attachments` are file names too** (in the list, the item, `/state`, `/snapshot`, a
Needs you entry's `queue`, and `item_created`, where they're `{name, sha256, …}` objects
without `path`): `hash_v` 4 hashes the name (§4). 0.7.2b served the full PC path there.

| Field | Charset, length |
|---|---|
| `ws` | **always the workspace id** as `GET /workspaces` lists it (e.g. `orchestrator-09525dbb`), ≤ 64, in every body and event: never a path (0.7.2b; `/needs`, `/state` and `/questions` served the PC path before) |
| thread name | 1–48 of `[A-Za-z0-9_-]`, starts with a letter or digit, not with `orchestrator`; `orchestrator` alone is the alias for the workspace's orchestrator |
| `mid` | decimal u64 |
| `turn_id` | 8–64 of `[A-Za-z0-9_-]`, made by the phone |
| item id | e.g. `q10`, ≤ 64 |
| need id, question id (e.g. `q1795887000000-0a1f`), queued id | ≤ 64; a need id for a queue item is `queue:<item id>` or `manual:<item id>` (the one id with `:`) |
| media id | `<mid>` or `<mid>.<i>` (digits; `i` from 1); upload id `u_` + 10 Crockford |
| attachment `name` | a file name; may hold other characters: percent-encode it in the path; the signed target is the bytes as sent |
| upload `name` | 1–96 of `[A-Za-z0-9._ -]`, no leading dot, no `..` |
| `cursor`, `rev` | opaque, ≤ 128 of `[A-Za-z0-9_.-]` |
| `thread_epoch` | 8 lowercase hex |
| client id, nonce | §3 |

0.7.2b puts this table into `orchestrator-api.md`; `v1b2_limits_tests` checks every number in it
against the code, and every id the server makes against the charset.

## 8. Errors (Part 2 item 9)

`{"error", "message", "status", "request_id"}`, with `Retry-After` on 429.

| Error | UI action |
|---|---|
| `stale_view` (409) | "This changed: reload." Reload, show again, sign again |
| `epoch_changed` (409) | drop that thread from memory and reload it |
| `revoked_client` (401) | unpair: delete keys, clear memory, show "Pair again on the PC". From 0.7.2b it comes only for a correctly signed request |
| `bad_signature` (401) | one fixed message from 0.7.2b, also for an unknown or unverified id and a client without a `sign_key`: re-read `instance.json` and retry once; if it repeats, report it as a bug and offer "Pair again on the PC" |
| `decisions_off` (403) | "Phone decisions are off for this workspace. Turn them on on the PC." |
| `workspace_paused` (409) | "Paused." Offer resume (an intent) |
| `old_hash_version` (409) | "Decide this one on the PC" + Show on PC |
| `foreign_revision` (409) | "This draft came from somewhere else: decide it on the PC" |
| `not_latest` (409) | "Someone wrote after this message": reload, no edit |
| `use_queue_route` (409) | open the queue card instead |
| `use_questions_route` (409, 0.7.2b) | answer it with `chat_op` `answer` on `/questions/{id}/answer` (same id, `question_hash` subject) |
| `too_long_for_phone` (409) | "Too long to review on the phone" + Show on PC (deny still allowed for prompts) |
| `response_too_large` (500, 0.7.2b) | the reply would pass 768 KiB: ask again with a smaller `max_bytes` or `limit`; if it repeats, report it as a bug (the body is never sent cut short) |
| `window_only` (403) | Show on PC |
| `replayed_nonce` (409) | re-sign with a new nonce, same `turn_id` |
| `stale_ts` (401) | correct the offset from `server_time`, re-sign (from 0.7.2b only after a valid signature) |
| `missing_scope` (403) | "Not allowed for this workspace" |
| `intent_required` (401) | a bug in the tab: it sent request auth where an intent is needed |
| `not_pending`, `already_answered` (409) | reload; someone else got there first |
| `capacity_failed` (409) | show the reason; `force` is PC-only |
| `too_large` (413), `no_thumbnail` (415) | show the limit / offer `size=full` |
| `bad_range` (416, 0.7.2b) | a bug in the tab: one `bytes=a-b` range inside the file (`Content-Range: bytes */<size>` says the size) |
| `rate_limited`, `nonce_cache_full`, `too_many_streams` (429) | wait `Retry-After` |
| `starting_up` (503) | retry with backoff |
| others (400 `bad_request`, `reason_required`, `bad_cursor`; 401 `client_auth_required`, `bad_auth_header` (`unknown_client` is no longer sent from 0.7.2b); 403 `origin_refused`, `settings_off`, `spend_off`; 404 `no_*`, `not_found`; 409 `conflict`, `decide_failed`; 412 `rev_mismatch`) | show the message; report 401s as bugs |

## 9. The event stream (Part 2 item 3)

- `GET /api/v1/events?ws=a,b&types=…`, signed like any GET. **One stream for all workspaces**
  from 0.7.2 (C4).
- **No replay, no cursor.** `id:` is a per-connection counter for dedup only. After any
  reconnect, or on `resync`: `If-None-Match: "<rev>"` for each snapshot shown (304 if
  unchanged), and `messages?after=<last mid>&epoch=` for each thread on screen.
- Keep-alive comment every 15 s. A stream lives at most 24 h, then ends; reconnect.
- **Close reasons:** `client_revoked` (sent, then closed; drop the client); the 24 h limit;
  the server stopping; on open, `429 too_many_streams`. A slow reader isn't closed: it gets
  `resync` and should reload.

| Event | `data` (all carry `ws` from 0.7.2 unless app-wide) | `status`-only clients |
|---|---|---|
| `message_created` | `{ws, thread, mid, thread_epoch, turn_id, origin, tainted}` | not sent |
| `message_edited` | `{ws, thread, mid, rev}` | not sent |
| `turn_delta` | `{ws, thread, turn_id, part, n, text}` (`part` from 0.7.2b) | not sent |
| `turn_ended` | `{ws, thread, turn_id}` | not sent |
| `thread_changed` | reserved, **never sent** (no code path emits it, as built); ignore it if it ever arrives | not sent |
| `plan_changed` | `{ws, thread, plan}` (0.7.2b) | not sent |
| `queue_item_voided`, `item_created`, `item_decided`, `payment`, `digest`, … | the feed's shapes (`orchestrator-api.md`), plus `ws` | not sent |
| `needs_you` | `{ws, ref, entry_kind, priority, text, push, level_hint}`: once per new open entry, any priority (`urgent\|today\|week\|whenever`), from every workspace kind; entries older than the app's first start with this aren't sent | sent without `text` |
| `needs_you_changed` | `{ws, count, urgent, minutes}`, from every workspace kind | sent |
| (Command chat) | the Command chat's own Needs-you items send the same `needs_you` and `needs_you_changed` events, to clients that can read every workspace (or that key) | as above |
| `pause_changed`, `busy_changed` | counters | sent without `text` |
| `kill_switch` | `{paused, by, via, scope, …}` | only `paused`, `by`, `via`, `scope` |
| `client_enrolled` | `{name, fp}` (app-wide) | sent to every client |
| `client_revoked` | `{}` (to the revoked client) | — |
| `settings_changed`, `usage_changed` | app-wide | `"*"` read clients only |
| `resync` | `{event: "resync"}` | sent |

- `turn_delta`: start a new bubble when `part` changes; drop any `n` at or below the last
  seen; after `turn_ended` show the stored messages. Deltas may be dropped under pressure
  (latest-wins); never merge or reorder them.
- **Relay cost:** one SSE event = one `orch.event` frame, typically under 1 KiB. Each
  string field is at most 8,000 bytes (`fields_clipped: true` when cut) and a whole event's
  `data` at most 768 KiB (§7), so a frame stays under 1 MiB; an event that would be larger
  arrives as `resync` instead.

## 10. Untrusted text (Part 2 item 7)

**Per message (0.7.2b):** `origin` ∈ `you`, `client:<fp>`, `agent`, `system`, `buyer`,
`xws:<workspace>`, and `tainted` (false only for `you` and `system`).

**Per object:** `"tainted": [...]` lists the fields. Treat these as tainted even if a list is
missing: agent message text; question text and option labels; permission `tool` and `input`;
Needs you `title`, `tldr`, `why` and step texts; queue `payload`, `summary`, `tldr`, `line`,
`command` and attachment names; buyer messages; `capacity.note`; money and line notes;
schedule messages; notes and lessons bodies and `titles`; task list items; agent-made thread names;
media captions; inbox and upload names and contents; setting-request reasons and values;
every event `text`. As built (0.7.2b), the list is by field name and fails closed: it also
names `thread` wherever an object names a thread, a queue item's `file`, and fields the user
wrote that share a name (a workspace's `name`). A message carries `tainted: true|false`
instead of a list; error bodies carry none. Only a message (an entry of `messages`, or the
`message_created` event) carries `origin` or a boolean `tainted`: anywhere else the server
drops those keys before it marks, so agent JSON can't bring its own.

**Rules:** display only, `Text(verbatim:)`; `\n` shown as ⏎ and other control characters as
`\u{…}` (this covers option labels and titles too); no data detectors, no tappable links
without a full-URL sheet, no remote image loads, no Siri or TTS, never to a model, never
logged in plain text, never on disk on the companion app server, never in a push except
Orchestrator's fixed texts, never to a test device unless fake. Put no buttons inside
tainted text. The tab is blank in the App Switcher. Hashes are over the raw bytes.

**Fake servers (C9):** an agent on the PC could point the companion at a fake server. It
can't get a usable signature (every card is recomputed), but it could show fake chat, as a
real agent could in its own thread. So: the companion checks `install_id` and that the port
belongs to `orchestrator.exe` from its installed path, and the tab never treats chat text as
an instruction to approve.

## 11. Clocks, idempotency and rate limits (Part 2 items 6 and 11)

- `ts` window: `now − 120 ≤ ts ≤ now + 5`, `now` the PC clock. **+5 s stays.** Your rules
  (never queue an intent; drop past `exp = ts + 110`; refuse to sign at an offset over 30 s;
  never move `ts` toward a relayed time) fit.
- A resend with the **same nonce and body** within 120 s: if the first succeeded, the stored
  reply comes back and nothing happens again (intents too): show "sent", no second prompt.
  If the first failed, `409 replayed_nonce`, with no side effect: re-sign with a new nonce
  and the same `turn_id`.
- Reads 20/s (burst 60), writes 2/s, intents 30/min per key, stops never below 1/s;
  digest-now, test notification and show-window once a minute. A reconnect burst of ~10
  `messages?after=` fits. All of the companion's traffic counts against its one client.
- Ten bad signatures in 5 minutes mark the client suspect (one heads-up an hour); it's never
  locked out.
- **Chat history on the phone is in memory only** (the user's decision): on each launch the
  tab reloads with `messages?before=` pages within the response cap.

## 12. The legacy feed and `biz.decide` go

The user dropped the legacy business key and `biz.decide`; `orch_sign_key` is the only
Orchestrator signing key. Until `the companion app's status note` says the tab uses v1 only, `/api/business/*`
keeps working byte for byte. The first Orchestrator release after that removes the signed
legacy routes, the legacy read feed, the legacy phone enrolment and its keys. The companion app: don't
build anything new on `biz.*`, and tell us when nothing calls `/api/business` any more.

## 13. Changelog per release (Part 2 item 12)

| Release | What the tab gets | The companion app slice |
|---|---|---|
| **0.7.1** (shipped) | pairing (v1 bundle), `req` and vectors, every read, SSE (`message_created`, `turn_delta`, `turn_ended`), resume by `mid` and `rev`, stop, tidy-up, "via" chat, questions, queued messages, new thread (default model) | protocol, route table, companion client, relay (can be built now) |
| **0.7.2** | every 0.7.2 intent kind and vectors, `decide`, the native Allow and the C3 rule, `ws` on every event (C4), stateful delta redaction (C5), `orchestrator-api.md` v1 section | signing: `orch_sign_key`, the Face ID session, `payload_hash` recompute, decide, batch, revise, done, alerts, resolve, resume, "you" send, inbox; Business tab onto v1 |
| **0.7.2b** | the decisions switch in every workspace kind, `chat_op` (with `subject`), `chat_intent_only`, the kill-switch body-picks-kind rule, permission prompts, media fetch and upload, kill switch off, task lists, handoff, model choice, `turn_delta.part`, response caps and `max_bytes`, `origin`/`tainted` on messages, `install_id` in `GET /`, the limits table, the `instance.json` fix | all chat as "you"; permission sheet; images, video, PDFs; attachments; kill switch off; task list; handoff; model picker |
| **0.7.3** | `settings`, `spend`, `setreq` (with `target`), `SETTINGS_V1`, the app-wide switches; notes and lessons stay on the PC; schedules also need `chat`; QR pairing (`GET`/`POST /api/v1/pairing`, §2) and Replace | settings, budget and spend screens; agents' setting requests; the Orchestrator pair sheet (scan, Type a code, the §2 key order, the route and its states) |
| **retirement** | `/api/business/*` removed | nothing (the companion app has moved) |

**`instance.json`:** `{"port", "token"}` in Orchestrator's data dir. Until 0.7.2b it can
briefly be written in place: re-read on bad JSON, and after 1 s on a refused connection or
`401`. On v1 read only `port`.

## 14. Testing

- Only against a **scratch Orchestrator** (`target\debug\orchestrator.exe`, `ORCH_HOME` a
  scratch dir) and a **test companion**; never the user's installed app or companion.
- `--test` devices get fake data only; pushes are fake. Real data reaches the phone only at
  L4, with the user's OK.
- `OrchVectorTests` copies `api-vectors.json` unchanged. Canary: a companion holding a fake
  `sign_key` gets no intent accepted.

## 15. Open questions for the companion app

1. Is 64 KiB per event and 768 KiB per response right for your link, given the 1 MiB frame?
2. Should the tab carry the pairing line itself, or the companion read it? Either way it
   stays off the hub, logs and disk.
3. Anything else: a SERVER ask through the orchestrator, folded into `api-design.md` before
   the release that ships it.
