# 0.7.3 pairing notes: QR pairing route, Replace, Allow text

For the owner of `orchestrator-api.md` (it lives in another workspace) and for reviewers.
Design: `docs/api-design.md` §1.3 step 7 (Replace), §1.3.1 (QR pairing), §8 "QR pairing for
phones, and Replace (0.7.3)".

## 1. Delta for orchestrator-api.md

### New routes (no request auth; they grant nothing)

`GET /api/v1/pairing` → `200 {"install_id": "<26 Crockford>"}`. Public (it's in every signed
string). Says nothing about whether a pairing is live.

`POST /api/v1/pairing`, body `{"bundle": {<the v1 bundle, §1.3 step 3>}}`, nothing else,
unknown fields refused, at most 4 KiB. It puts a phone's bundle into the one live QR pairing,
where it waits for the user's native Allow. Holding a bundle enrols nothing; only the
fingerprint typed in the native Allow dialog does.

- Both routes are reached only by an exact match of method and path (`GET`/`POST`,
  `/api/v1/pairing`, no trailing slash, case as written, nothing percent-decoded). Any other
  spelling or method goes through ordinary request auth (`401`).
- They refuse every credential, unread: `Authorization`, `Orch-Intent`, `X-Orch-Token`, the
  MCP secret header, or any query string → `401 bad_auth_header`. A bad `Host` or any
  `Origin` is refused as on every v1 route.

Answers to `POST` (all but `410` and `503` need both pops to verify against the live QR
pairing's install id and challenge):

| Case | Answer |
|---|---|
| first valid bundle | `202 {"state":"waiting"}` (held) |
| a resend: the same `dev`, `read_key` and `sign_key` (any signature bytes) | `200 {"state": "waiting" \| "enrolled" \| "cancelled" \| "contested" \| "expired"}`; an end state is answered for 60 s after it's reached, then `410` |
| `enrolled` only | also carries the new client's id: `200 {"state":"enrolled","client":"c_7Q2M9KX4"}`; use it as `client=` in the first `Orch-Sig` request |
| a different valid bundle while one is held | `409 offer_contested`; the first poster then hears `contested`; the pairing is cancelled |
| anything else: no QR pairing live, a paste pairing live, expired, wrong install, pops that don't verify, no `sign_key`, keys already paired | `410 offer_gone` "no pairing is waiting for this code", the same body for every case (apart from the random `request_id`) |
| more than 2 pop checks already running for 2 s | `503 busy`, `Retry-After: 1`; retry. Never a lockout, never `429` |
| body over 4 KiB, not JSON, unknown fields, malformed bundle (version, `dev`, key encoding, equal keys, `pop_s` without `sign_key`) | `400 bad_request` |

New error codes for the §2 registry: `409 offer_contested`, `410 offer_gone`, `503 busy`.

The companion keeps the exact bundle bytes it sent and resends them (every 3 s while
`waiting`). A new `read_key` or `sign_key` for the same code is a second device and burns the
offer.

### Replace

A phone pairing (paste or QR) can replace a live phone client. The old client keeps working
until the new client's **first authenticated request** (request auth or an intent); that
request revokes the old client (and any other never-connected try aimed at the same old
client) in one state write. The old client gets `client_revoked` on its stream and `401
revoked_client` afterwards. So the phone and the companion keep the old client's keys until
the new client's first request authenticates, and delete them only then. A new client that
never connects leaves the old one working. A lost or stolen phone is revoked, not replaced.

### The Allow text (rewrite of the 0.7.2 wording: Allow is no longer a click or key press)

"Allow is a separate native Orchestrator window. It names the client, the permissions it gets
in each workspace and, for Replace, the phone it replaces. Click into its box, type the 10
characters of the fingerprint your phone shows (case, dashes, O/0 and I/L/1 don't matter), then
click Allow with the mouse or touchpad. Keys from other programs, pasted text and button
messages do nothing. The window never shows the fingerprint. For a QR pairing this window is
needed for every pairing, whatever is ticked; for paste pairing it's needed when `decide` (and,
from 0.7.3, `settings` or `spend`) is ticked."

### QR pairing in short

The window shows `orch-pair:v1:<install_id>:<challenge>` as a QR code (byte mode, error
correction M, version 4 or lower) in a separate capture-excluded Orchestrator window; it never
reaches the webview. Parsers full-match
`^orch-pair:v1:[0-9A-HJKMNP-TV-Z]{26}:[0-9A-HJKMNP-TV-Z]{10}$` and refuse more than 64
characters. The manual form is `ORCH-XXXX-XXXX-XX` (the challenge; the prefix is optional when
typed). See `api-vectors.json` → `qr_line`.

## 2. Design clarifications (approved by the orchestrator, 2026-12-02)

1. **The end record.** §1.3.1 says the challenge is forgotten when the pairing ends, and also
   that a resend (pops verified) hears the end state for 60 s. Both hold as built: at the end
   the QR window closes and the live offer is gone, but an in-memory end record keeps
   `{challenge, the held bundle's dev/read_key/sign_key, state, client id}` for 60 s, used only
   to verify a resend of the held bundle; everything else gets `410`. It's never written to
   disk, the hub, a log, state.json or the webview, and it's wiped at 60 s (a timer, and on
   read) and on app exit. Only an end with a held bundle writes one (with nothing held there's
   nothing to resend), so a new start doesn't wipe the previous pairing's `enrolled` answer.
2. **A burn closes the QR window.** The burn text ("Pairing cancelled: a second device used
   this code. Someone may have seen it. Start again.") goes to the pairing view and an urgent
   toast, not the QR window.

## 3. Other choices made while building (for review)

- **`410` bodies** keep the §2 error shape, so they include the random `request_id`; tests
  compare everything else byte for byte (body without `request_id`, and the headers without
  `Date`).
- **Malformed bundles get `400`**, not `410`: those checks don't depend on any code, so they
  reveal nothing. A missing `sign_key` gets `410`, as the design lists it.
- **Keys already paired** (or revoked, or a legacy phone key) in a QR bundle get the uniform
  `410` and don't touch the offer (paste pairing says so in the view).
- **Failures counted** for the heads-up are bundles that parse but don't verify against a live
  QR pairing or a live end record; with nothing live there's nothing to count.
- **The Allow dialog's `HardwareAllow`** now carries the grants as well as the Replace target
  (§1.3.1 "with the fingerprint and the grants"); confirm refuses if either changed after the
  dialog opened.
- **`replaces` in state.json** isn't bound into the enrolment record. Editing state.json while
  the app is closed can already revoke any client (`revoked_at`), so a planted `replaces` adds
  no power.
- **The credential check** on the pairing routes is its own test
  (`qr_route_refuses_credentials_unknown_fields_and_big_bodies`), covering the same cases as
  the `v1_refuses_agent_credentials` harness (which iterates `ROUTES`; the pairing routes
  aren't in that table because they take no auth).

## 4. Tests and mutation runs (builder, 2026-12-02)

All in `src/api/pairing_tests.rs` unless named. Each mutation was applied, the named tests
run, and the file restored byte for byte (script: apply, `cargo test -q <filter>`, restore).

**Q1 Replace (c838ad4), 4 tests:** swap at the first authenticated request (old and stale
tries revoked in one write, `client_revoked`, audit, survives a restart's check); a
never-connecting try leaves the old phone working and a later Replace still works; revoked /
non-phone / unknown targets refused at start and at Allow; a target or grants switched after
the dialog opened refused at confirm. Mutations, all caught: M1 drop the target check against
the `HardwareAllow`; M2 the `HardwareAllow` built without the target (caught after routing the
test through `HardwareAllow::from_ask_for_test`, the same builder `ask()` uses); M3 drop the
grants check; M4 the swap revokes nothing; M5 the swap skips stale tries; M6 no re-check of
the target at Allow; M7 a target of any kind; M8 `replaces` not stored (old never replaced).

**Q3 route (81107f8), 9 tests:** hold then resends (same bytes, `s → n − s`, signed again
with fresh randomness) answer `waiting`, `enrolled` carries the id, `410` after 60 s; a second
device (other `sign_key`, `read_key`, `dev`) burns (409, `contested`, window closed, urgent
toast, audit); every `410` case identical (none live, paste live, wrong challenge, wrong
install, bad `pop_r`, bad `pop_s`, no `sign_key`, keys in use, expired); paste and QR refuse
each other, `qr` for a PC program refused, a failed capture exclusion drops the offer, 5
offers per 10 min; QR Replace through the dialog; credentials (Orch-Sig, Bearer, Orch-Intent,
X-Orch-Token, MCP secret header, `?t=`) refused on GET and POST, unknown fields and > 4 KiB
refused, GET answers `{install_id}` only; the near-miss table (`/pairing/`, `/Pairing`,
`/pairing/x`, `PUT`, `DELETE`, `PATCH`, `HEAD`, `//pairing`, `p%61iring`, `/PAIRING`) gets
`401 client_auth_required`, Origin and a bad Host refused on both; a 12-task flood of
non-verifying bundles never gets `429` and the real bundle is held, one heads-up; a canary
challenge never reaches the begin result, audit, state.json, app log, pairing view or
events/toasts. Mutations, all caught: drop the burn (as a resend, and as a replace); drop the
`pop_r` check; drop the `pop_s` check; compare signature bytes instead of the three values;
forget the challenge at the first answer; answer the expired case differently; a rate limit
(`429`) under load; prefix no-auth match; case-insensitive no-auth match; the 0.7.2
decide-only rule for QR; `enrolled` without `client`; `waiting` with a `client`; paste takes a
QR pairing's bundle; `qr` for a PC program; a failed capture exclusion keeps the offer;
credentials not refused; the heads-up every time; the route touches a paste pairing; no
key-reuse check at hold; offers uncapped; a bundle without `sign_key` accepted; the end
record kept past 60 s (23).

**Vectors (`src/api/vectors.rs`, `qr_line_vectors_hold`):** mutations caught: the line check
without the 64 cap and part count; `O` not read as `0` in a typed code; the manual code in
the fingerprint's shape.

Full suite at 81107f8: 619 passed, 0 failed, 11 ignored (the existing window tests).

## 5. §12.8 record: the QR encoder (checked 2026-12-02)

- **Crate:** `qrcode` (kennytm/qrcode-rust). **Current release today: 0.15.0** (`cargo info
  qrcode`, crates.io), rust-version 1.85. The companion app uses 0.14; the API we need is the
  same.
- **Licence:** MIT OR Apache-2.0, read from `LICENSE-MIT.txt` and `LICENSE-APACHE.txt` in the
  0.15.0 package. Allowed; nothing is copied in, so no notice is needed beyond the dependency.
- **Pin and features:** `qrcode = { version = "=0.15.0", default-features = false }` (no
  features at all: `std` isn't needed for `Bits`/`QrCode::with_bits`). With defaults off it has
  no dependencies (its only optional one is `image`); Cargo.lock gains only `qrcode 0.15.0`.
- **Use:** byte mode forced through `Bits::push_byte_data`, error correction M, the smallest
  version 1–4 that fits (a 50-byte line needs version 4: 62 bytes at M). Painted as rectangles
  in `WM_PAINT`; no image is ever made.
- **Fit:** builds clean in debug and test; release size not measured (the crate is small, pure
  Rust, no dependencies).

## 5a. Fixes for review-073b-qr (81831f2: FIX-REQUIRED, 1 MED, 5 LOW)

- **MED, the real line isn't checked:** paste and QR now build the line in one function
  (`pairing_line`, clients_app.rs), and `the_pairing_lines_the_app_builds_pass_the_qr_line_rule`
  runs `qr_line_ok` on 20 real paste lines and on the line the QR window receives. Mutations
  caught: lower-case line, an extra field, the window given another line, a 9-character
  challenge.
- **LOW, the cap and the 2-parts check:** a 52-character "an extra field" refused vector;
  removing the 2-parts check is now caught. Removing the 64 cap still survives: it's an
  equivalent mutant (any line passing the structure is exactly 50 characters), kept as the
  length-first precheck the design asks for; said so at `qr_line_ok`.
- **LOW, refused typed codes:** each has a `why`, one case per reason (9, 11, 15 with the
  prefix, a fingerprint and one more, U, another prefix, the prefix twice, other punctuation,
  empty, the prefix alone). Mutation caught: the reason dropped.
- **LOW, `$`:** the `about` note says to full-match at the true end of the string (`\z` or a
  full-match call), not a `$` that matches before a trailing newline.
- **LOW, `0RCH-`:** the design (§1.3.1, "O/0 ... don't matter; the ORCH- prefix is optional")
  makes no exception for the prefix, so the reference reader now maps O/0 before stripping
  it: `0RCH-...` reads as `ORCH-...`. Typed vectors added; mutation caught: `0RCH` refused again.
- **LOW, `allow(dead_code)` on `manual_code`:** already gone in dbab397 (Q2): the window paints
  the text form with it.
- `docs/api-vectors.json` regenerated; only the `qr_line` key changed (checked by diffing the
  parsed JSON against HEAD).

## 5b. Fixes for review-073b-q (c838ad4+81107f8+dbab397: FIX-REQUIRED, 1 MED, 4 LOW) and rereview-073b-qr

- **MED, nothing kept src/api from driving pairing:** `mcp::tests::no_agent_or_http_path_can_drive_pairing`
  scans every production file under src/api (recursively, test files and test modules cut),
  mcp.rs and web.rs for the window-only pairing calls (`client_enroll_begin`, `_begin_qr`,
  `_bundle`, `_ask`, `_confirm`, `_cancel`, `qr_window_ended`, `pairing_shutdown`,
  `native_qr::open/close/answered`, `native_allow::ask`), and checks that the pre-auth route's
  only App calls are the install id, the pop-check slots and `pairing_answer`. web.rs's list
  gains `qr_window_ended`, `pairing_shutdown` and `pairing_answer`. Mutations caught: O7 (the
  route cancels the live pairing) and four variants (ends the window, shuts pairing down, a v1
  handler closes the QR window, the route calls another App function).
- **LOW, the 10 minutes ended as `cancelled`:** `qr_window_ended` ends the pairing `expired`
  (at its `expires`) once its time is up, else `cancelled`; the window's timer fires a second
  after `expires`. Test: `the_window_ending_at_the_ten_minutes_is_expired_not_cancelled`.
- **LOW, a window for a pairing that ended while it opened:** after `open` returns, the App
  closes the window if its pairing isn't the live one any more (and the start answers "The QR
  pairing ended: start again"). If `open` gives up waiting (5 s), the window it was making is
  never shown and is destroyed. Tests: `a_pairing_ended_while_its_window_opens_leaves_no_window`
  (the test seam now models the real window: a close during opening reaches nothing) and the
  hidden-desktop `a_window_open_gave_up_on_is_never_shown`.
- **LOW, anyone could post the close message:** the window's private messages (`MSG_ANSWERED`,
  `MSG_CLOSE`) count only with a per-window random token in wParam; other copies do nothing.
  And however the window is destroyed, `WM_DESTROY` ends the pairing (fail closed), except
  after the App's own close. Test (hidden desktop): `foreign_messages_do_nothing_and_any_destroy_ends_the_pairing`.
  `PostMessageW` is used only to post to this process's own QR window (its handle from `LIVE`),
  never to another process's or the foreground window; tests that exercise it run only on the
  hidden desktop (`ORCH_UI_TESTS=hidden`).
- **LOW, timing showed whether a pairing was live:** a bundle that doesn't verify always costs
  the same two pop checks: the live challenge or a throwaway one, then the end record's or a
  throwaway one. Test: `a_failed_bundle_costs_the_same_whether_or_not_a_pairing_is_live`
  (counts the checks for: nothing live, live, an end record, both). Residual: the work done
  after a bundle verifies differs, but only a caller holding the code gets there.
- **rereview LOW:** `qr_line_ok` checks the 64-character cap before anything else, as its
  comment says.
- Mutations for this round: 10/10 caught (L1 cancelled at timeout; L2 no close after a race;
  L2w a given-up window shown; L3a/L3b foreign close/answer obeyed; L3c WM_DESTROY doesn't end
  it; L4a/L4b no throwaway check; W9 and W10 again on the new close path), plus O7 and 4
  variants. The Q2 list (W1-W13) was rerun on the new window code.

## 5c. Fixes for rereview-073b-q (5d9a729: FIX-REQUIRED, 1 MED, 3 LOW)

- **MED, the scan stopped at a `mod x;` declaration:** one shared test helper,
  `src/test_scan.rs` (`production`, `sources`), used by the pairing scan in mcp.rs and by
  api/mod.rs's ClientProof/WindowSeal scans (their copies removed). It cuts out each inline
  `#[cfg(test)] mod x { … }` block up to the `}` at its own indent and keeps reading after it;
  a `mod x;` declaration cuts nothing. Its own tests: a declaration doesn't end the scan, code
  after an inline test module is kept, a nested test module ends at its own indent, CRLF.
  Mutations caught: the reviewer's `app.client_enroll_cancel(` in api/mod.rs production code;
  a `ClientProof {` literal there (the mod.rs scan had the same hole); O7, O7d; web.rs calling
  `qr_window_ended`; and three mutations of the helper (a declaration ends the scan, cut to the
  end of the file, a block ends at any closing brace).
- **LOW, two QR starts at once:** `client_enroll_begin_qr` holds a start lock for the whole
  start (pairing and window). Test: `only_one_qr_start_runs_at_a_time` (two threads; the test
  seam records windows opening together). Mutation caught: the lock removed.
- **LOW, a handle handed over just as `open` gave up:** the window checks "given up?", shows and
  hands over its handle under one lock; `open`, after giving up, takes that lock, sets the flag
  and closes any handle already handed over (`MSG_CLOSE` with the window's token, to our own
  window). Tests (hidden desktop): the window checking after `open` gave up, and checking
  before but handing over after (test-only delays widen the race). Mutations caught: the late
  handle not closed; the window showing outside the lock; a given-up window shown.
- **LOW:** the redundant `_tests.rs` check is gone (the scan now filters on `tests.rs`).

## 5d. Fixes for rereview2-073b (0c2bedb: PASS-WITH-NITS, 2 LOW)

- **LOW, a test module with no close at its indent was cut to the end of the file:**
  `test_scan::production` now takes the file name and panics, naming the file and line, when
  an inline test module has no `}` alone at its indent (e.g. `} // end tests`), instead of
  silently dropping the rest of the file. Test: `a_test_module_without_its_close_fails_loudly`.
  Mutation caught: the silent cut back. No current source file trips it (the full suite runs
  every scan).
- **LOW, a QR start held a tokio worker:** the `client_enroll_begin` IPC op runs on
  `spawn_blocking` (it can wait up to 5 s for the window, and starts queue on the start lock).
  Not unit-tested (window IPC); build and suite only.

## 5e. Fixes for redteam-073b (acc9c2f: PASS-WITH-NITS, 2 LOW)

- **LOW, the route took JSON arrays:** serde reads a struct from a sequence, so
  `[[1,dev,read_key,sign_key,pop_r,pop_s]]` was held. `POST /api/v1/pairing` now requires the
  body and the bundle to be JSON objects first (the same `400 bad_request` as other malformed
  bodies). Paste pairing (`client_enroll_bundle`) is unchanged. Test:
  `qr_route_refuses_array_shaped_bodies` (array body with array or object bundle, object body
  with an array bundle: 400, the offer untouched; the object form still 202). Mutations caught:
  no object check; the body checked but not the bundle.
- **LOW, the heads-up was a liveness oracle:** every bundle that parses but doesn't verify is
  counted, whatever is live (once-an-hour cap and the uniform `410` unchanged). Test:
  `the_failure_heads_up_is_the_same_idle_or_live` (50 failures raise one heads-up idle and live;
  50 more raise none). Mutation caught: counting only while something is live.

## 6. Status

Built: Q1 Replace, Q3 the route and offer state, the `qr_line` vectors, Q2 the native QR window.

**Q2 (`src/native_qr.rs`, tests `src/native_qr/tests.rs`).** One window on its own thread;
created without `WS_VISIBLE`, `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` then
`GetWindowDisplayAffinity` must read it back, only then shown (else never shown, the offer is
dropped). Every `WM_PAINT` reads the affinity first (`decide`: Blank and the offer ends if it's
gone; then Answered; then Hidden while minimised or locked; then the text form or the QR).
`WM_PRINT`/`WM_PRINTCLIENT` fill white. `WM_SETTEXT` ignored; the only child controls are
Cancel and Show the code as text. The window's copy of the line is overwritten at an answer, at
a blank paint and when its state drops. Cancel, close, expiry and a lost affinity call
`on_end` once; the App's `close` doesn't.

- Pure tests (always run): the paint decision table, the manual code, and a QR round trip
  through an independent v1-4 byte-mode reader (byte mode, M, version 4 for a 50-byte line).
- Window tests (8, `#[ignore]`, `ORCH_UI_TESTS=hidden`, hidden desktop via `native_allow`'s
  `HiddenDesktop`; the window thread refuses the input desktop under test): created hidden and
  shown only after the read-back; a failed read-back never shows or paints; affinity cleared ->
  blank and the offer ends; WM_PRINT/WM_PRINTCLIENT into a grey DIB -> all white; minimised and
  locked paint no code (and come back on restore/unlock); an answer stops the code for good;
  text form, Cancel and close end it once; WM_GETTEXT is the title and WM_SETTEXT changes
  nothing. All 11 pass on this PC (the exclusion does stick on a hidden desktop).
- Mutations (13/13 caught, `q2_muts.json`): shown before the affinity; no read-back at
  creation; paint skips the read-back; print paints the code; minimised shows the code; lock
  ignored; an answer doesn't stop the code; WM_SETTEXT honoured; Cancel doesn't tell the App;
  the App's close tells the App again; created visible; optimal segments instead of byte mode;
  the answer decided before the affinity.
- **Not done:** the L2 capture probe list (PrintWindow 0/PW_CLIENTONLY/PW_RENDERFULLCONTENT,
  BitBlt from screen and window DCs, WGC, DXGI duplication, Magnification) and the L3 run
  through a scratch instance with the reference signer. Nothing was shown on the user's
  desktop.
