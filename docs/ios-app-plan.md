# Orchestrator on the iPhone: plan

Status: **design only, no app code.** Written 2026-11-29 from `docs/api-design.md` (§7 and
§8), `agent-business/integrations/atlas-connection-design.md`, and Atlas at `D:\dev\Atlas`
(`atlas/ios`, `MAC_SESSION.md`, designs 14, 16, 17 and `docs/plans/business-tab.md`). Nothing
here gets built without the user's go-ahead.

**Decided 2026-11-29:** option A (a tab inside Atlas); Q2 (a) the chat-only phone key (later
dropped, below); Q3
as recommended, with gaps 1–6, uploads, handoff, model choice and task lists all in
**0.7.2b**, and settings, spend and budget in **0.7.3**. The design is in
`docs/api-design.md` §8 (0.7.2b, 0.7.3) and Atlas's spec in `docs/atlas-handoff.md`, which
replaces the planned `orchestrator-phone-spec.md`. Where this page differs, those win.

**Then the tab decisions (same day, `api-design.md` §9.7–9.11):** one Face ID per tab
session (it locks on leaving the tab, after 15 minutes with no input, and 30 minutes after
unlock even in continuous use, the user's decision); chat to a paused workspace counts as Face ID while the tab is
unlocked; chat history on the phone in memory only (this replaces §2's message cache); the
legacy business key and `biz.decide` dropped, and the legacy routes removed once Atlas has
moved. With one Face ID per session the chat-only key (Q2 (a), gap 1's proposal) adds
nothing, and **the user decided to drop it**. The body below is brought in line with
these.

## TL;DR

Build it as an **Orchestrator tab inside the Atlas iPhone app** (option A). Atlas already
has the hard parts: the encrypted link from the phone to home (including away from home),
pairing, Secure Enclave keys with Face ID, push notifications, and a Mac session that
builds and ships the app. A separate app would have to build all of that again, and it
would need a way in from outside that the user already ruled out ("off the PC: through
Atlas only").

Orchestrator ships first: **0.7.2** (Face ID-signed decisions), then a new **0.7.3** for
the rest of parity. 0.7.3 isn't in `api-design.md` yet. It needs defining, along with
seven gaps the phone exposes (§3). Atlas's threads build the tab, and the Mac session
compiles and tests it, the same way it builds the Business tab now. Atlas's orchestrator
recommends the same. **Our side is the API plus a spec handed to Atlas** (§3.1).

**"Every feature, exactly the same" has a ceiling**, by design rather than effort. Pairing
new clients, widening permissions, the API key, setup and opening files on the PC stay on
the PC. That's because an agent could otherwise use the phone path to give itself power.
Everything else can reach the phone.

## What you'll be able to do

- See **every workspace** and every thread, with the same messages as the PC and the
  agent's reply streaming in live.
- **Chat** in any thread or with any workspace's orchestrator: send, queue for after the
  turn, edit your last message, start a new thread, stop a turn, and answer an agent's
  multiple-choice questions.
- See the **images, video, audio and PDFs** agents show you, and attach photos or files.
- Work through **Needs you**: pin, snooze, mark done, dismiss, or answer.
- **Approve or reject** queue items (one at a time or in a batch), edit then approve, and
  finish manual tasks. Each one takes Face ID.
- Answer **permission prompts** ("Allow this tool?") with Face ID (needs an API addition).
- **Pause** a workspace or the kill switch with one tap. Resuming takes Face ID.
- Read **money, lines, budget, schedules, usage, notes and lessons**.
- Get a **push** when something needs you, at the levels already set in Atlas's Attention
  settings (Busy, DND, quiet hours).
- Change **settings, spending and budgets** with Face ID, once 0.7.3 adds them.
- Not on the phone, ever: pairing clients, permissions, the API key, setup, opening files
  on the PC. The tab has a "Show on PC" button for these. (From 0.7.3 the tab **scans** the
  pairing QR the PC shows, but the pairing is still started, scoped and allowed at the PC,
  by typing the phone's fingerprint into the native Allow dialog: `api-design.md` §1.3.1.)

---

## 1. Where it lives: two options

**A. An Orchestrator tab inside Atlas.** Built in `D:\dev\Atlas` by Atlas's own threads. It
uses Atlas's link: phone ⇄ the Atlas server (E2E encrypted) ⇄ the PC companion ⇄
`127.0.0.1` Orchestrator `/api/v1`.

**B. A separate Orchestrator app** in this repo (`ios/`). It would need its own pairing,
keys, a link from the phone to the PC, and push.

| | A: tab in Atlas | B: separate app |
|---|---|---|
| **Effort** | Medium. A new message family (`orch.*`) in three Atlas places (protocol, server relay, PC companion) plus the SwiftUI tab. Business tab views (`QueueView`, `ItemCard`, safe text rendering) are reused. | Large. Everything in A's tab, plus pairing, a transport, reconnect, away-from-home access and push, all written again and red-teamed again. |
| **Signing keys** | A new Secure Enclave key (`orch_sign_key`) for v1 intents, the only Orchestrator signing key on the phone. It's separate from Atlas's approve key; the legacy business key is dropped. It's set up in a Settings row Atlas already plans to have. | The same kind of key, but in a new app with its own enrolment UI. No difference in strength. |
| **Secure Enclave and Face ID** | Reused, no passcode fallback. One Face ID per tab session (the user's decision 7, which overrides red team M3's "fresh `LAContext` per signature, reuse 0"): the tab's own context, one tap per signature, the Share extension asking each time (`api-design.md` §8 0.7.2b). | Written again. The same rules apply, and they could be got wrong again. |
| **Away from home** | Atlas's direct link (Orbi :443 → atlas-front, SNI knock, pinned TLS) already works. Orchestrator opens no port. | Needs Later-A (a session channel plus a host key) **and** a way in: either a port on the PC (ruled out), Tailscale (being retired), or a relay you'd have to run. This goes against the user's decision §9.1. |
| **Who sees plaintext** | The Atlas server and the PC companion see Orchestrator data, which is the user's own machines (§1.8). Every decision is still the phone's signature, checked by Orchestrator, so Atlas can't approve anything. | With Later-A, only the phone and Orchestrator see it. That is cleaner, but it's the only real gain. |
| **Push** | Atlas's APNs sender and its levels, Busy, DND, quiet hours and critical ring (business-tab §2A). | A new APNs key and a sender, on the PC or a server: a second push secret, which Atlas already declined (business-tab decision 4). |
| **Reuse** | Transport, pairing, push, the Attention settings, the design system, safe text rendering, demo transport and Mac pipeline. | Only the API and its vectors. |
| **Who builds it** | Atlas's threads: ios (Swift), ios-server (the atlas relay), pc (the companion). This repo builds the API. | This repo's threads, which have no Swift or iOS history. |
| **Mac loop** | It exists already: `MAC_SESSION.md`, the `mac` branch, `MAC_NOTES.md`, team, bundle ID, TestFlight. One new step is added. | A second Xcode project, bundle ID, App ID, profiles, App Store Connect record and TestFlight track, and the Mac session learns a second repo. |
| **Costs** | It ships on Atlas's schedule. It needs scoped exceptions to design 14 §6 ("Not doing: multi-device sync") and to design 13's no-image-message rule, for this tab only. If the Atlas server is down there's no phone access, even at home (17 §11). | Independent releases. It doesn't depend on the Atlas server being up. |

**Recommendation: A.** It is the only option that keeps "through Atlas only" without a new
listener, and it reuses almost everything that's hard. Its costs (Atlas's schedule, two
scoped exceptions) are cheap to accept. B's one real gain, no plaintext on the Atlas
server, can come later inside A through Later-A if it's ever wanted.

**The Business tab** (business-tab B5, being written now) becomes the business view inside
the Orchestrator tab. Don't block B5. Build the Orchestrator tab after it lands, reuse its
views, and move it from the legacy `biz.*` feed onto v1 in slice A6 below. The legacy
routes stay until `atlas-status.md` says Atlas has moved, and then go in the next release:
the user has decided this (`api-design.md` §8, "Retiring the legacy routes").

---

## 2. How option A carries v1

```
iPhone, Orchestrator tab                      phone wire: feature "orch", t="orch.*"
  │  Atlas E2E phone channel (LAN :8771, or 443 direct link when away)
Atlas server: mobile/orch.py                  relay only; memory-only; no cache of history
  │  link v2, hub feature "orch"
PC companion: atlas_desktop/orch/             ONE v1 client: read_key held here (DPAPI)
  │  http://127.0.0.1:<port>/api/v1, Authorization: Orch-Sig …
Orchestrator ≥ 0.7.2
```

- **Reads, the event stream, stops, tidy-ups and chat "via phone"** are signed by the
  companion's `read_key`. The phone asks with `orch.req {route_id, params, body?}`, where
  `route_id` comes from a **fixed table** that mirrors `ROUTES`. There are no free-form
  paths, so a compromised server can't make the companion call arbitrary routes.
- **Intents** are built and signed on the phone with `orch_sign_key`, from fields the phone
  showed and recomputed (§1.6). They're forwarded byte for byte as `orch.intent {route_id,
  params, header, body}`. Atlas verifies nothing and stores nothing.
- **Live:** the companion holds one `GET /events` stream for all granted workspaces and
  forwards each event as `orch.event`. It never merges deltas. On reconnect the phone does
  §4: `If-None-Match: <rev>` for snapshots, and `messages?after=<mid>` for each thread it
  has open.
- **Streaming:** `turn_delta` events are forwarded as they come, latest-wins with no queue
  (17b §0). The phone drops any `n` it has already seen. After `turn_ended` it trusts the
  stored message, not the deltas.
- **The phone cache:** chat history is kept **in memory only** (the user's decision 9) and
  reloaded with `messages?before=` after each launch. Only the last snapshot of each
  workspace may be stored, with Data Protection `complete`, dropped on unpair. That's the
  scoped exception to "no multi-device sync".
- **Data rules** carry over unchanged from business-tab §3, for **all** `orch.*` data: it
  never reaches a model, is never logged in plain text, is never on disk on the Atlas
  server, never goes to test devices unless fake, and is shown with `Text(verbatim:)` with
  hidden characters made visible. The tab is blank in the App Switcher.

---

## 3. API dependency: what Orchestrator ships first

**Shipped (0.7.1):** pairing, request auth, every read, stop, tidy-up, chat "via client",
SSE with `message_created`, `turn_delta` and `turn_ended`, and resume by `mid` and `rev`.
That's enough for a read-and-chat tab.

**0.7.2, as designed (§8):** intents for decide, batch, revise, control (unpause), done,
inbox, alert Needs you actions, resolve and "you" chat; the `decide` scope; the native
Allow dialog; vectors for every kind; and the `orchestrator-api.md` v1 section. **The phone
can't sign anything until this ships**, and Atlas builds only against shapes that file
documents.

**0.7.3, which doesn't exist yet and must be added to `api-design.md`:** "full parity" =
Later-B (settings, spending and budget as phone intents, never confirms from an on-PC
client), plus gaps 1–7 below. Each needs a review like 0.7.2's.

**Gaps the phone exposes** (as found; how each is now handled is in `api-design.md`
Appendix A, PH1–PH10):

1. **Chat "as you" needs Face ID on every message.** *(Superseded: with one Face ID per tab
   session, "you" chat is signed by `orch_sign_key` inside the session, and the chat key
   below was dropped.)* A chat intent is Face ID with reuse 0,
   so a phone that wants "you" status prompts on every send. Without it, the message shows
   "via Atlas", the agent sees it as not from the user, and it waits in a paused business
   workspace. That breaks "every message the same". *Proposal:* a second Secure Enclave key
   for `kind=chat` only (`orch_chat_key`, `.privateKeyUsage`, usable while the phone is
   unlocked, no biometry), enrolled alongside `sign_key`. An agent on the PC still can't
   use it. Decisions stay on Face ID. (Question 2.)
2. **Permission prompts** (Allow, Always allow, Deny) are `403 window_only`. An agent that's
   waiting on one blocks until you get to the PC. *Proposal:* `intent:permission` over
   `lp(prompt_id) lp(sha256hex(prompt text)) lp(choice)`, with Face ID. "Always allow" stays
   PC-only, because it widens permissions.
3. **No route serves a message's media.** `show_media` images, video, audio and PDFs, and
   pasted images, have no v1 route (only queue attachments do). *Needs*
   `GET …/threads/{t}/media/{id}?size=thumb|full` (read scope, capped, with range requests
   for video).
4. **There's no way to upload from the phone.** A send's `attachments` must be files the
   app already recorded, and `inbox` is a Face ID intent per file. *Needs*
   `POST …/threads/{t}/media` (chat scope, capped per file and per day) that returns an id
   to attach. Resumable uploads can stay cut.
5. **Thread extras:** confirm that `GET …/threads/{t}` carries the task list
   (`update_plan`), and add **handoff** (`POST …/threads/{t}/handoff`, chat scope), and
   **model or backend choice** on a new thread. Today it's the default model only.
6. **The app-wide kill switch** (`outbound_paused_all`) has no intent that clears it. §3.6
   already says 0.7.2 must decide this. Without it, a phone can turn the kill switch on but
   never fully off.
7. **Cross-workspace messages and agents' setting requests** are window-only. Answering a
   setting request is a settings change, so it belongs in 0.7.3 as a Face ID intent.
   Cross-workspace messages could stay PC-only.

### 3.1 What Atlas's orchestrator asked for, and where each stands

Atlas's orchestrator independently recommends option A (an Orchestrator tab extending
`business-tab.md`, with one pairing, one transport, one Secure Enclave key set and one push
path). It needs these from the API:

| Atlas needs | Status | What's left on our side |
|---|---|---|
| A full read API: snapshot, event stream, per-workspace views | **Shipped in 0.7.1** (`/snapshot` with ETag, `/state`, `/events`, every §3.7 view) | Document `route_id`s and caps for the relay; media read (gap 3) in 0.7.2b |
| A hash spec plus vectors for **every** decision type | `payload_hash` recipe and legacy vectors are in `docs/api-vectors.json` (0.7.0); `req` and `enroll-pop` vectors came in 0.7.1 | 0.7.2 adds vectors for every intent kind (decide, batch, revise, control, done, inbox, need, resolve, chat, revoke), plus `files_hash` and entry-text hashes; 0.7.2b adds `permission`, `kill_all` and `chat_op` (with each subject); 0.7.3 adds `setting`, `spend`, `setreq` |
| Signed-decision routes, verified in Orchestrator | Designed (§1.6) | **Build 0.7.2** (slice O1) |
| Window-only enrolment | **Shipped in 0.7.1** (paste pairing, fingerprint, per-workspace grants) | 0.7.2 adds the `sign_key` path with the native Allow dialog (X1). **0.7.3** adds QR pairing (the user asked, 2026-11-29): a capture-excluded native QR of the same pairing line, scanned in the tab, the bundle back over the companion's loopback `POST /api/v1/pairing`, the typed-fingerprint Allow for every QR enrolment, and Replace (`api-design.md` §1.3.1) |
| Documented size limits and charsets | Charsets are in §1.4; body caps per route exist in code | Write one table into `orchestrator-api.md`: body cap per route, event `text` length, max pending, thumbnail max, attachment and inbox caps, workspace-id and thread-name charsets (no `\|`, no control characters) |
| An atomic `instance.json` | Written by temp file and rename, **but** it falls back to an in-place write when a reader holds the file open (`src/main.rs:796`) | Say so in `orchestrator-api.md`, so the companion keeps re-reading on bad JSON (business-tab B2 already does). Or retry the rename longer instead of falling back |

**Our side, if A is chosen, is the API plus a spec handed to Atlas.** All app code, the
relay, the companion and the Mac steps are built in `D:\dev\Atlas` by Atlas's threads.
This repo builds O1–O3, keeps `docs/api-vectors.json` and `orchestrator-api.md` current,
and keeps one hand-off spec, **`docs/atlas-handoff.md`** (it replaced the planned
`orchestrator-phone-spec.md`): the `route_id` table, every intent's field list, the
vectors, the caps and charsets, and the tainted-field list. Atlas builds against that file
and `orchestrator-api.md`, as it does for the Business tab today.

**Session channel and relay (Later-A): not needed for A.** Atlas is the relay. Later-A
(host key, E2E session) is only worth building if the user wants the Atlas server to stop
seeing plaintext. It would also close B2 for reads (a fake server showing a wrong view).
Keep it deferred.

**For Atlas's relay** (no Orchestrator change, but it has to be written down in
`orchestrator-api.md`): a stable list of `route_id`s, the §3.9 event names, size caps per
route, and which fields are tainted. The relay's 4-workspace cap (B2) has to go for v1.

---

## 4. Screens and features

| Phone screen | Desktop feature | v1 routes | Release |
|---|---|---|---|
| **Home: workspace list** (status chips, Needs you count, paused, busy) | Sidebar workspace list | `GET /workspaces`, `…/status`, events `needs_you_changed`, `pause_changed`, `busy_changed` | 0.7.1 |
| **Workspace: thread list** (live status, resolved group) | Sidebar threads | `GET …/state`, `…/threads`, `thread_changed` | 0.7.1 |
| **Chat** (orchestrator or a thread): messages, live streaming, task list, origin label | Chat pane, streaming, task list | `…/messages?after/before`, `message_created`, `turn_delta`, `turn_ended`, `message_edited` | 0.7.1 (task list: gap 5) |
| Composer: send, queue (long-press), edit last, stop | Composer, Alt+Enter, edit/retry, stop | `POST …/messages`, `PATCH …/messages/{mid}`, `…/queued*`, `POST …/stop` | 0.7.1 via; 0.7.2 "you" (gap 1) |
| Attach photo or file; view images, video, PDF | Paste/drop, `show_media` | gaps 3 and 4 | 0.7.2b |
| New thread, handoff, resolve | Thread create, ⇄ handoff, ✓ resolve | `POST /threads`, gap 5, `intent:resolve` | 0.7.1 / 0.7.2b / 0.7.2 |
| **Questions** (multiple-choice from agents) | `ask_user` cards | `GET …/questions`, `POST …/answer` | 0.7.1 |
| Permission prompt sheet | Allow / Deny cards | gap 2 | 0.7.2b |
| **Needs you** (all workspaces, then per workspace) | Needs you pane | `GET /needs`; actions `act` (ordinary) / `intent:need` (alerts) | 0.7.1 / 0.7.2 |
| **Queue**: cards, payload as main content, thumbnails, approve/reject, batch, edit-then-approve, manual done | Queue pane | `…/queue`, `…/attachments`, `intent:decide`, `batch`, `revise`, `done`, `POST …/files` | 0.7.1 read / 0.7.2 |
| Inbox drop (Share extension "Send to Orchestrator") | Inbox / clipboard drop | `intent:inbox` | 0.7.2 |
| **Business: Today, Money, lines, budget, schedules** | Money pane, lines, budget | `…/snapshot`, `…/money`, `…/lines`, `…/budget`, `…/schedules` | 0.7.1 |
| **Controls**: pause workspace or outbound, kill switch, phone feed or decisions off; resume | Pause buttons, kill switch | `PUT …/pauses/{t}`, `PUT /kill-switch`, `PUT …/phone`; resume `intent:control` | 0.7.1 / 0.7.2 (gap 6) |
| **Usage** (plan %, gates, timing), refresh | Usage panel | `GET /usage`, `POST /usage/refresh` | 0.7.1 |
| Notes, lessons, brief (read) | Brief / notes panes | `…/notes`, `/lessons` | 0.7.1 |
| Search | Search | `GET /search` | 0.7.1 |
| Digest now, test notification, "Show on PC" | Digest, notify test, tray | `…/digests/send-now`, `…/notifications/test`, `POST /app/show` | 0.7.1 |
| **Settings, spending, budget, schedules edit, busy mode** | Settings pane, Manage | `intent:setting`, `spend`, `setreq` | 0.7.3 |
| Settings › Orchestrator: key fingerprints, enrolment bundle, Face ID setup | Settings → API clients (PC side) | pairing is in the window; `DELETE /clients/me` by `intent:revoke` | 0.7.1 / 0.7.2 |
| Orchestrator tab › **Pair**: scan the PC's QR (or **Type a code**), Face ID, then "Fingerprint: type this on your PC"; the old keys are kept until the new pairing's first request succeeds | Settings → Clients → Pair a client → Phone through Atlas → **Replace "<old phone>" or Add another (chosen on the PC, named in the native Allow)** → Show QR code, then the native Allow | `GET`/`POST /api/v1/pairing` (from the companion), then `GET /me` | 0.7.3 |
| Pushes and the Today glance (counts only) | Phone notifications | via Atlas `biz.alert` levels | existing |
| **PC only, with a "Show on PC" button** | Pairing, permissions, vault, setup, import, close workspace, update, open file | — | never |

---

## 5. Build plan

Slices in order. "SEC" means Opus writes it and a fresh-context Opus red team reviews it
before it's called done (Atlas's rule and ours). Every Orchestrator release goes through
the usual review and release flow and testing in our own scratch instance.

| # | Slice | Built by | Depends on | Gate |
|---|---|---|---|---|
| **O1** | **0.7.2** signed intents, as designed | this repo | — | SEC; the X1 Allow-dialog tests; release review |
| **O2** | **0.7.2b** phone gaps 1–6 ("you" chat ops, the decisions switch in every workspace, permission intent, media read and upload, kill-all clear, task lists, handoff, model choice), limits table, `instance.json` fix; designed in `api-design.md` §8 | this repo | O1 (Q2 and Q3 answered 2026-11-29) | design review, then SEC review |
| **S** | The hand-off spec (`docs/atlas-handoff.md`) and the §3.1 docs: route table, intent fields, vectors, caps, charsets, tainted fields, `instance.json` note | this repo | O1 (updated after O2 and O3) | review by this repo, then Atlas's planner reads it back |
| **A1** | `orch.*` protocol models, the `route_id` table and vectors (copied from `docs/api-vectors.json`) | Atlas pc thread (protocol) | S | strict review |
| **A2** | Companion v1 client: paired once in the Orchestrator window, `read_key` in DPAPI, the route-table proxy, one SSE stream, intents forwarded byte for byte, the canary-key test | Atlas pc thread | A1 | **SEC** |
| **A3** | Atlas server `mobile/orch.py`: relay only, memory-only, `src` check for test devices, isolation and canary tests, push hints through the existing levels | Atlas ios-server thread | A1 | SEC-lite |
| **A4** | iOS tab, read and chat "via": wire, store, demo fixtures, home, threads, chat with streaming, questions, Needs you, Queue (read), business views, controls (stop only) | Atlas ios thread; the Mac compiles | A1 (demo); A2 and A3 for live | Mac build, ⌘U counts, screenshots |
| **A5** | iOS signing: `orch_sign_key`, the Face ID tab session and its lock rules, fingerprints and bundle in Settings, the lost-phone steps, `payload_hash` recompute, decide, batch, revise, done, alert needs, resolve, resume, "you" chat, permission sheet | Atlas ios thread | O1, O2, A4 | **SEC**: a red team on "what you see is what you sign", and on silent signing from every entry point outside the tab (assistant, Siri, notification actions, widgets, deep links, the Share extension) |
| **A6** | Move the Business tab onto v1, then retire the legacy `biz.*` path and `biz.decide` (the user's decision); the legacy routes go in the next Orchestrator release | Atlas ios and pc threads | A5 | regression on the B5 vectors |
| **O3** | **0.7.3** full parity: settings, spend and budget intents and gap 7 (gaps 4 and 5 moved to 0.7.2b); QR pairing and Replace (`api-design.md` §1.3.1) | this repo | O2 | design review, then SEC (a red team for QR pairing) |
| **A7** | iOS parity: settings and spend screens, uploads, handoff, model choice, Share extension inbox; the QR pair sheet (scan, Type a code) and the companion's `/api/v1/pairing` client (`atlas-handoff.md` §2) | Atlas ios thread | O3 | Mac loop, SEC for settings |
| **P** | Proof: muted end to end, then live | Atlas deploy owner and pc; this repo for the scratch instance | each of A4, A5, A7 | L3 muted, then L4 on the phone |

**Proof (P), every time:** a **scratch Orchestrator** (`target\debug\orchestrator.exe` with
`ORCH_HOME` set to a scratch dir) paired with a **test companion instance**, never the
installed app or the user's running companion. A `--test` phone device receives fake data
only. Pushes are fake. The real phone sees real data only at L4, with the user's OK.

**How work crosses repos:** this repo never writes in `D:\dev\Atlas`. When O1, O2 or O3
ships, this repo updates `agent-business/integrations/orchestrator-api.md`, and the
orchestrator messages the Atlas session to start the next A slice. The Atlas ios thread
adds each iOS slice as a new step in `atlas/ios/MAC_SESSION.md`, which it owns.

### 5.1 The Mac build and test loop (the same pattern as Atlas today)

The PC threads write the Swift. The Mac session is the **only** compiler and device tester.
**The user has to be at the Mac** for each run: to start the session, plug in and unlock
the phone, do Apple portal and Xcode prompts, and pass the Face ID checks.

1. **PC side writes.** The Atlas ios thread commits Swift under `atlas/ios/Atlas/Orchestrator/`
   and `Screens/Orchestrator/`, and tests under `AtlasTests/`. It registers the new files in
   the committed `Atlas.xcodeproj` (or the Mac regenerates the project with XcodeGen as a
   fallback). It then adds a step **(t) Orchestrator tab** to `MAC_SESSION.md` with the
   wire files to read, the vectors to copy unchanged, the order, the tests, the screenshots
   and the "never" rules. The orchestrator tells the user: "Mac: do step (t)."
2. **Mac pulls and builds.** In `~/atlas`: `git pull` from the share, open
   `atlas/ios/Atlas.xcodeproj`, build, and fix compile errors one at a time with the
   reason in each commit message. Swift 5 mode, iOS 17, no third-party packages.
3. **Tests (⌘U on a simulator).** `OrchVectorTests` (every shared vector; a failing vector
   is a wire mismatch to **report**, never edit), `OrchStoreTests` (out-of-order `rev`,
   `epoch_changed`, `after=<mid>` resume, dropped `n`), `OrchSigningTests` (A5: the
   phone's strings match `api-vectors.json` byte for byte, and it refuses to sign on a
   hash mismatch).
4. **Demo screens.** Simulator with `-AtlasDemo`: screenshots in dark and light of each
   screen in §4, including a long streamed reply, hidden-character markers, a failed
   capacity check and the "Show on PC" stub.
5. **Real phone** (iPhone 17 Pro over USB, or TestFlight) only once the PC side says the
   test companion serves `orch` with the fake feed. Live data only at L4.
6. **Report back.** A newest-first entry in `MAC_NOTES.md` (build result, compile fixes
   with file and reason, test counts, failing test names, screenshots, and **SERVER** asks).
   Push to `mac` and say "pushed mac". The PC side merges `mac` and acts on the SERVER asks.
7. **TestFlight** after each slice passes: Archive, upload, install, check that pushes
   arrive (production APNs).

**Gates:** a slice is done only when (a) the PC-side review passes (SEC slices: an Opus red
team), (b) the Mac reports a clean build and ⌘U green, (c) the demo screenshots are
reviewed, and (d) for live slices, the muted proof (P) passes.

### 5.2 First-time Mac setup (only what isn't done yet)

The Mac is already set up for Atlas (its session has reported steps (i)–(p)). On that Mac,
option A needs **nothing new** beyond step (t). These are the full steps for a fresh Mac,
or to check the current one:

1. Install **Xcode 16 or newer** from the Mac App Store. Open it once and let it install
   the iOS components.
2. In Terminal, run `xcode-select --install`, then
   `sudo xcode-select -s /Applications/Xcode.app`.
3. **Sign in:** Xcode › Settings › Accounts › **+** › Apple ID. Sign in with the Apple ID on
   the developer team (`6LSJ5V6T2X`). Check that the team shows as a paid team, not a
   "Personal Team", which can't use push or TestFlight.
4. **Get the code:** in Finder, Go › Connect to Server › `smb://<PC name>/Atlas`, so it
   mounts at `/Volumes/Atlas`. Then in Terminal:
   `git clone /Volumes/Atlas ~/atlas`.
5. **Claude Code on the Mac:** install it, run `claude` inside `~/atlas`, and start it with
   "Read atlas/ios/MAC_SESSION.md and do the step the PC side named."
6. **Open and sign:** open `~/atlas/atlas/ios/Atlas.xcodeproj`. Under Signing &
   Capabilities, choose **Automatically manage signing** and team `6LSJ5V6T2X` on the Atlas
   target and each extension.
7. **The phone:** plug it in and tap Trust. Turn on Settings › Privacy & Security ›
   Developer Mode and restart. In Xcode, pick the phone and press Run. If iOS says
   "Untrusted Developer", go to Settings › General › VPN & Device Management and tap Trust.
8. **A simulator for tests:** Xcode › Settings › Components, then get an iPhone 17 Pro
   simulator runtime.

(Option B would add a second App ID, an App Store Connect record, its own APNs key and a
clone of `github.com/therealfunnyfood/Orchestrator` on the Mac. That's another reason for A.)

---

## 6. Questions for the user

1. **Build it inside Atlas, as an Orchestrator tab that absorbs the Business tab?**
   *Recommendation: yes (option A).* It reuses the link, keys, push and Mac pipeline, and
   it keeps "through Atlas only".
2. **Should messages you send from the phone count as yours without Face ID each time?**
   Choose between (a) a no-Face-ID phone key for chat only, so it works while the phone is
   unlocked, (b) Face ID on every message, or (c) messages show "via Atlas" and wait while
   a business workspace is paused. *Recommendation: (a).* Agents on the PC still can't use
   it, and approvals keep Face ID.
3. **How far should parity go beyond today's design?** *Recommendation:* add permission
   prompts with Face ID ("Always allow" stays on the PC) to 0.7.2b, and settings, spending
   and budget with Face ID in 0.7.3. Pairing, permissions, the vault, setup and opening
   files stay PC-only for good.
