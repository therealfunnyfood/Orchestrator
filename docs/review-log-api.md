# Review log: api

One log per area (see dev-playbook.md §2). Reviewers commit only this file. No names, no secrets.
The release check (tools/release-check.ps1) counts a commit as reviewed only if its short hash is on a log line whose
verdict field is exactly PASS or PASS-WITH-NITS.

## Log
Format: `- date | review id | short hashes (joined with +) | VERDICT | findings`
- 2026-11-29 | review-setreq | 6f5759c+69f1a0e | PASS-WITH-NITS | 0.6.8 request_setting_change; nits fixed in 69f1a0e (backfilled)
- 2026-11-29 | review-070 | 0b24c60+49d82a7+a3b4f40+8bac89f+797fa9f+5494569+5f44972 | PASS | 0.7.0 cleared after review fixes (backfilled; hash list inferred from the 0.7.0 commits)
- 2026-11-29 | review-071a | 10791df+23c1c4b | PASS | 0.7.1 core (client registry, pairing, auth, read routes) cleared; its fixes landed in 87aa75c (backfilled)
- 2026-11-29 | review-071b | 87aa75c+a7d0c71+3b658b0 | FIX-REQUIRED | 0.7.1 writes (stop, act, chat, SSE); findings fixed in 40ef83b (backfilled; finding detail not recorded)
- 2026-11-29 | review-071b | 87aa75c+a7d0c71+3b658b0+40ef83b+f4b1471 | PASS-WITH-NITS | 0.7.1 writes after re-review of the fixes (backfilled)
- 2026-11-29 | review-072a | 445ab9a | FIX-REQUIRED | HIGH native Allow key path: focus movable to Allow without hardware (native_allow.rs:129-154,295); HIGH clickjack by moving/enabling the dialog (native_allow.rs:108-127); HIGH native tests inject input on the user's desktop (native_allow/tests.rs:59,88,112); MED fingerprint overlay (§1.8); MED key-path mutation survives + silent skip (tests.rs:72,88); MED dup code (check_grants twice clients_app.rs:262-281, kill scope parse v1_intents.rs:385); 7 LOW (route kind for label, replay before sig, no kill_on test/vectors, attachment swap, revision ids, split attribution, §1.6 doc). Intent strings, verification, C3 and scopes OK. Mutations by reasoning only: 7 of 8 killed. Not built or run.
- 2026-11-29 | design-072b-073 | 782cd60 | FIX-REQUIRED | design only (api-design rev 3, atlas-handoff.md, ios-app-plan.md). HIGH phone-decisions switch is business-only in code, so every 0.7.2b "you" chat, chat_op and permission intent in a development workspace is decisions_off forever (api-design 0.7.2b chat_op, §1.6 step 5; src/app/v1_intents_app.rs:41). 6 MED: PUT /kill-switch takes two kinds against the one-kind rule; setreq doesn't sign target; chat_op answer/need_answer don't bind the question or entry text; "tab locks when left" written as "leaves the app"; no rule that each signature needs a tap on its own card, or that the session LAContext is the tab's only; no lost-phone procedure. 1 MED stale ios-app-plan (orch_v1_key, M3 reuse 0, chat key, legacy kept). 11 LOW. Shared token: nothing new reachable. Not built or run (design review). Details below.
- 2026-11-29 | design-072b-073-rr1 | 7b2e58a+63f11fb | FIX-REQUIRED | diff-only re-review of the fixes for 782cd60. Closed: HIGH, MED1, MED2 (vector deferred to the 0.7.3 build on purpose), MED3 for need_answer and edit, MED4 (the orchestrator's call: tab leave + 15 min without input, recorded as relayed), MED5, MED7 except one row, LOW1-11. Open: MED new, from the MED3 fix: the `answer` subject hashes "the questions JSON exactly as served", which the phone can't rebuild from parsed JSON (api-design l.1063, handoff l.185, l.241); MED6 partial: api-design's lost-phone step 2 leaves out the app-wide `PUT /phone` and says decisions off means "the phone can sign nothing that runs", untrue from 0.7.3 (l.1028-1033), and `PUT /phone` isn't in the 0.7.3 routes table (l.1486-1493). 2 LOW. 30-min cap consistent in all three docs. Design only, nothing run. Details below.
- 2026-11-29 | design-072b-073-rr2 | 782cd60+7b2e58a+63f11fb+7ec893e | PASS-WITH-NITS | diff-only re-review of 7ec893e: both rr1 MEDs and both LOWs closed (question_hash over typed fields in both docs with vectors and a test; app-wide PUT /phone in lost-phone step 2, the 0.7.3 routes table and tests, with the corrected sentence; §1.6 exception; ios-app-plan vectors row). 1 LOW nit: say that question_hash and the need entry-text hash are over the full stored fields, which GET …/questions and …/needs serve unclipped. Design cleared for the 0.7.2b/0.7.3 build. Design only, nothing run.
- 2026-11-29 | review-072a-rr1 | ce0a4dd | FIX-REQUIRED | diff-only re-review of the 445ab9a fixes (typed-fingerprint Allow). Closed: HIGH 1 key path, HIGH 2 clickjack, HIGH 3 tests on the desktop, overlay MED in the dialog, key-path mutation MED. New: MED keystroke redirection on open (focus on entry, no delay, Enter submits; native_allow.rs:384-385); MED webview still shows the fingerprint (ui/app.js:4132); MED stale api-design §1.3/§1.8/X1 and the UIAccess-hardware limit unstated (native_allow.rs:12-14); MED dead Handles.cancel (native_allow.rs:58); 3 LOW (deviceType not checked, test guard vs Default desktop, same_dir not canonical). Mutations run: 4 of 4 killed. Hidden-desktop tests run: 3 passed.

## Review details

### design-072b-073: 782cd60 (api-design.md rev 3, atlas-handoff.md new, ios-app-plan.md): FIX-REQUIRED, 1 HIGH, 7 MED, 11 LOW
Fresh Opus-high design review. Checked against the user's decisions in the brief: tab in Atlas; one Face ID per tab
session, locks when left or after 15 min idle; paused-workspace chat needs Face ID and an unlocked tab counts; phone
history in memory only; orch_sign_key the only phone key, no chat-only key; 0.7.2b gaps, 0.7.3 settings/spend/budget;
safety-critical only over IPC or signed intents; no 0.7.4. Also read for consistency: agent-business
integrations/orchestrator-api.md (v1 and deprecation sections), and the code for phone_decide, set_notify, configure,
schedule and the permission-prompt preview.

VERDICT: FIX-REQUIRED

HIGH  api-design.md §8 0.7.2b, "chat_op" (l.1023: "§1.6's check order applies, including the decisions switch"), §1.2 decide row (l.141), atlas-handoff.md §5.2 (l.185-187) — the "Allow approve / reject from paired phones" switch exists only for business workspaces: `phone_decide_on` is `kind == "business" && phone_decide` (src/app/v1_intents_app.rs:41-42), and `set_phone_decide` refuses other workspaces (src/app.rs:4522). So in every development workspace each `chat` and `chat_op` intent (all phone chat, since `chat_intent_only` is on by default) and every `permission` intent (where most permission prompts happen) answers `403 decisions_off`, with no way to turn it on. The headline 0.7.2b features don't work outside business workspaces, and a builder has to guess between dropping the switch for development workspaces (a loosened guard) and extending it. — Decide it in the design: extend the same window-only-on switch to every workspace kind for intents from 0.7.2b (`phone_decide_on` drops the business check; `set_phone_decide` accepts every kind; the IPC/UI shows it for development workspaces), off by default. Tests: in a development workspace, chat_op and permission give `decisions_off` with it off and run with it on; turning it on over the API gives `window_only`. Mutation: restoring the business-only check fails the "on" test.

MED  api-design.md §1.6 rules (l.321 "Each intent route accepts exactly one kind"), §3.6 (l.531), 0.7.2b kill switch (l.1112, l.1120); atlas-handoff.md §4 (l.135-138) and §6 (l.267); orchestrator-api.md v1 intents table (`PUT /api/v1/kill-switch {on:true}` kind `control`) — `PUT /kill-switch` takes `control` (kill_on, `ws` `*` or empty) for `{on:true}` in shipped-0.7.2 docs and the hand-off §4, and `kill_all` for `{on:false}` from 0.7.2b, but api-design §3.6 and hand-off §6 list `{on:true}` as `req` only, and both docs state one kind per route. A builder or Atlas gets the route-to-kind check from whichever table it reads. — Write one rule: on `PUT /kill-switch` the kind is chosen by the body (`on:true` → `control` or request auth; `on:false` → `kill_all` only), add `intent:control` to §3.6 and hand-off §6, and test both cross-overs (a `control` signature with `on:false`, a `kill_all` signature with `on:true`) give `bad_signature` and change nothing.

MED  api-design.md 0.7.3 intents table (l.1364), atlas-handoff.md §4 (l.130) — `setreq` signs `ws, request_id, op, old/new fields_hash, decision` but not `target`, while `setting` and `spend` sign it (l.1362, l.1366). For ops with a target (schedule id, line id, thread name), a view that shows a different target for the same request id gets the phone's signature over the real one whenever both targets' current fields hash the same (e.g. two lines at default limits). That breaks §0.3 / pitfall 6 (sign every value the user is shown). — Add `lp(target)` after `lp(op)` in `setreq`, with a vector and a test that a mismatched target gives `stale_view`.

MED  api-design.md 0.7.2b chat_op table and string (l.1013-1023), atlas-handoff.md §5.2 (l.189-195) — `answer` and `need_answer` bind only the question/entry id and the answer JSON, not the question text, options or entry text. The alert-entry `need` intent binds `sha256hex(title\ntldr\nwhy)` for exactly this reason (S1, l.312). A rewritten question ("delete the old branch?" shown as something harmless) gets a "you" answer the agent reads as the user's own words, and in a development workspace may act on. A real agent can phrase a question badly, but it can't make the user's signed answer attach to a different question; a fake view can. — For these two ops, set `ref` to `id "\n" sha256hex(question text and option labels as shown)` (or entry title/tldr/why for `need_answer`); the server recomputes it and answers `stale_view` on a mismatch. Vectors and a test.

MED  api-design.md 0.7.2b (l.963-964, l.976-977), §9.7 (l.1491-1492), atlas-handoff.md §5.1 (l.173-174) — the brief's decision is "the tab locks when left or after 15 min idle"; the design invalidates the LAContext only when the **app** leaves the foreground. Switching to another Atlas tab (Atlas's own assistant, other screens in the same process) leaves the Orchestrator session unlocked. — Invalidate when the user leaves the Orchestrator tab as well as the app (the stricter reading, matching "when left"). Define "idle" as no user input in the tab (incoming events and streaming don't reset it). If the relayed wording really was "leaves the app", record that quote in §9.7 and note the other-tab case as accepted.

MED  api-design.md 0.7.2b "On iOS" (l.972-980), atlas-handoff.md §5.1 (l.171-176) — with one session LAContext, the per-signature Face ID was also the proof that the user meant this one action. Nothing now says that a signature needs a tap on that item's own card, or that the context is used only for `orch_sign_key` and only by the tab. Atlas's other code in the same process (its assistant, App Intents and Siri, notification actions, background refresh, a deep link) could sign silently while the session is open, and the Share extension ("Send to Orchestrator", `intent:inbox`) can't share the tab's context at all. — Add to both docs: every signature comes from a user tap on the card showing exactly the signed fields (no batch auto-sign, no signing from a notification, Siri, App Intent, deep link or background task); the session LAContext is held by the tab, passed only to `orch_sign_key`, never to Atlas's approve key; the Share extension evaluates its own Face ID each time. Make it part of Atlas's A5 SEC red-team checklist.

MED  api-design.md §1.3 step 7 (l.216-224), 0.7.2b "honest security cost" (l.982-991), atlas-handoff.md §2 step 8 (l.75-77) — the key lifecycle has enrol, revoke and replace, but no lost-phone procedure: (a) revoke exists only in the window, so a user away from the PC can't revoke; (b) a thief who snatches the phone mid-session can keep the tab unlocked as long as they keep using it (only the idle timer ends it); (c) until the retirement release, the legacy phone enrolment is a separate client and a v1 revoke doesn't touch it; (d) a new face or fingerprint on the phone voids `orch_sign_key` (`.biometryCurrentSet`), so the user needs the PC to pair again, and the dead client stays enrolled until replaced. — Add a "Lost or replaced phone" subsection to both docs: revoke in the window (the v1 client and, before retirement, the legacy phone); away from the PC, any client with `stop` (e.g. the companion, from another Atlas device) can turn off `decide`/`settings`/`spend` per workspace with `PUT …/phone`, which stops every intent; pair the new phone with Replace. Propose to the user, as a question and not built unasked, an absolute session cap (e.g. 60 min) on top of the idle timer.

MED  docs/ios-app-plan.md l.75, 76, 114, 156, 190, 199, 252-253, 258-259 — the body still says `orch_v1_key` (the key is `orch_sign_key`), "a fresh LAContext per signature, reuse duration 0 (red team M3)", the chat key (gap 1, slice O2 and A5 "orch_chat_key if Q2 is yes", the vector row "0.7.2b adds … the chat key"), `orchestrator-phone-spec.md` (replaced by atlas-handoff.md), and A6 "the legacy biz.* path stays until the user says otherwise" (the user has decided it goes). The banner says the other docs win, but A5 is the SEC slice Atlas's ios thread builds and gates on, and the M3 line states the opposite of decision 7. Neither api-design nor the hand-off records that M3 (reuse 0) is superseded by decision 7. — Fix those rows. Add one line to api-design 0.7.2b and hand-off §5.1: "Atlas red team M3 (fresh LAContext, reuse 0) is superseded by the user's decision 7; no passcode fallback and `.biometryCurrentSet` still hold."

LOW  api-design.md l.1001, §9 closing note (l.1501-1502), Appendix A PH1 (l.1572); ios-app-plan.md l.17-18 — "the user should confirm" / "pending the user's confirmation" on dropping the chat-only key. The brief records the decision as made ("no chat-only key"). — Record it as decided, dated, in the user's words (§8 rule), and remove "pending".
LOW  api-design.md 0.7.2b Tests (l.1281-1327) — no test for the decided C9 mitigations on Orchestrator's side beyond `install_id` (fine, the port-owner check is Atlas's), but also none that `chat_intent_only` is on by default for "Phone through Atlas" pairings. — Add one.
LOW  api-design.md permission prompts (l.1063-1074) — the signed `input` is the window's preview, which in code is the pretty-printed full input clipped at MAX_FIELD with a "…[n more chars]" marker (src/app.rs:2121, src/events.rs:352). Fine, as long as `input_clipped` is computed from the length and not from the marker text (an agent can write that marker into its input). — Say so, and test an input that contains the marker but isn't clipped.
LOW  api-design.md C8 (l.1219-1222) vs §1.6 (l.359) and orchestrator-api.md ("stale_view … the nonce isn't used up") — C8 lists `stale_view` among the post-check-11 refusals that use up the nonce. `stale_view` is check 11 itself, so it doesn't. — Drop `stale_view` from that list.
LOW  api-design.md 0.7.2b handoff (l.1127-1129) vs atlas-handoff.md §6 (l.242, "`workspace_paused` (via)") — does a "you" (`chat_op` handoff) handoff run in a paused business workspace? api-design says it gives 409 unqualified. — Pick one: "you" runs, as for sends, matching the hand-off.
LOW  atlas-handoff.md §6 (l.254 body `{answer}`) vs §4 (l.132-134 `answers`) and orchestrator-api.md (`answers?`) — the field name differs. Also §6 l.259 lists `payload_hash` in the decide body where api-design §3.5 (l.513) doesn't (the shipped doc wins, but api-design is stale). — Align them.
LOW  api-design.md chat_op `edit` (l.1015) — binds `mid` but not `thread_epoch`. Within 120 s, a deleted and recreated thread can reuse the `mid`. — Put `epoch "\n" mid` in `ref`.
LOW  api-design.md 0.7.3 (l.1336-1337, l.1364, l.1378) — the settings/spend switches are "per workspace and app-wide", but it doesn't say which one gates an app-wide op, whether the decisions switch (§1.6 step 5) also applies to these kinds, or which `ws` a `setreq` for an app-wide op signs. — State them.
LOW  api-design.md 0.7.3 allowlist (l.1347) — `schedule` add/edit stores a message the app later sends to a thread (src/app.rs:3455-3460), so a `settings` grant reaches chat in a workspace without `chat` there. `notes`/`lessons` are content, not settings (the iOS plan row lists settings, spending, budget, schedules, busy mode). — Require `chat` in that workspace too for schedule add/edit, and confirm notes/lessons are in 0.7.3's scope, or move them out.
LOW  api-design.md 0.7.3 field encoding (l.1351-1354) — "lists joined by \n (elements may not contain \n)" doesn't say how free-text fields with newlines (notes, lessons, schedule messages) are encoded. — State that text fields are the raw UTF-8 inside `lp()`, and only list fields are `\n`-joined.
LOW  api-design.md media fetch (l.1086-1087) — symlinks and junctions are refused, but a hard link outside the data dir to a data-dir file (e.g. instance.json renamed with a media extension) passes a path-based check. — Refuse files with more than one link (`GetFileInformationByHandle` `nNumberOfLinks > 1`), or compare file IDs with the data dir's files.

Shared token: nothing in 0.7.2b or 0.7.3 adds a token-reachable route. v1 refuses it everywhere (the agent-credential harness covers new routes through `ROUTES`), and the legacy routes keep only their existing reach until retirement (unsigned `revise` and `pause`, already known).
Scope: nothing scheduled beyond 0.7.3, no 0.7.4; Later-A/B stay unscheduled. Retirement is gated on Atlas's move, as decided. The only scope question is the notes/lessons LOW.
Buildability against orchestrator-api.md: the 0.7.2 shapes match apart from the kill-switch kind (MED) and the `answer(s)`/`payload_hash` naming (LOW). The deprecation section matches §8 "Retiring the legacy routes".
NOT reviewed: docs/api-vectors.json (no vectors exist yet for 0.7.2b/0.7.3 kinds); api-design §0.7.0/0.7.1, Appendix A rows not touched by this commit, and Appendix B (skimmed); atlas-orch-tab-review.md read only in part; whether iOS honours a reused, evaluated LAContext for repeated Secure Enclave signatures without a prompt (believed yes; Atlas should prove it on a device before A5). No build, no tests, no mutations: design-only review, nothing to run.

### design-072b-073-rr1: 7b2e58a+63f11fb (diff `782cd60..63f11fb -- docs/`, the three design docs): FIX-REQUIRED, 0 HIGH, 2 MED, 2 LOW
Diff-only re-review. The range also holds dev-playbook.md and review logs from other commits; those weren't reviewed
here. The orchestrator ruled on two points beforehand: MED4 locks on leaving the tab plus 15 min without input (its
call, recorded in §9.7 as a clarification for the user), and MED2's vector waits for the 0.7.3 build. Both accepted.

Earlier findings:
- HIGH closed: the switch exists in every workspace kind, off by default, on only in the window, off by `stop`; tests in
  a development workspace and a mutation that restores the business-only check, in both the gate and
  `set_phone_decide` (api-design §1.2, 0.7.2b "The decisions switch in every workspace", Tests; hand-off §2 step 9, §5.2).
- MED1 closed: the body picks the kind on `PUT /kill-switch`, listed in §3.6, 0.7.2b and hand-off §4/§6; cross-over
  test and mutation. (§1.6 l.323 still states the rule with no exception: LOW below.)
- MED2 closed in design: `lp(target)`, taken from the stored request, in both docs, plus a test and mutation; the vector
  is deferred as agreed.
- MED3 closed for `need_answer` (entry-text hash, as `need`) and `edit` (`thread_epoch`, `epoch_changed`), with tests
  and a mutation. For `answer` the fix is unbuildable as written: new MED below.
- MED4 closed as ruled.
- MED5 closed: one tap per signature, the context held by the tab and `orch_sign_key` only, nothing outside the tab
  signs (with a test), the Share extension asks every time, and A5's red team covers it, in both docs and ios-app-plan A5.
- MED6 partly closed: the procedure is in both docs, the legacy pairing revoke is in, and the session cap is the
  user's 30 min (§9.12; no 60-minute text left). The api-design copy of step 2 is incomplete: MED below.
- MED7 closed except ios-app-plan l.197 (LOW below).
- LOW1-11 all closed: §9.11 records the decision, there's a default-on test, `input_clipped` comes from the length,
  C8 has the right list, handoff semantics are settled, `answers` and the body names match, the epoch is bound, the
  0.7.3 switches are stated, notes/lessons are out and schedules need `chat` and send "via", the lp list and free-text
  encodings are given, and hard links are refused on the handle.

VERDICT: FIX-REQUIRED

MED  api-design.md 0.7.2b chat_op table (l.1063) and string (l.1068-1073), atlas-handoff.md §4 (l.184-186) and §5.2 (l.241) — the `answer` subject is "`sha256hex` of the question's `questions` JSON exactly as served by `GET …/questions`". The phone gets that JSON inside a list response and parses it: Swift's JSON decoding doesn't keep the served bytes (key order, `\/` and `\uXXXX` escapes, whitespace, number forms), so it can't recompute the hash from what it shows. Hashing the raw slice it received means signing a server string, which pitfall 6 forbids. On the server, any field added to the question object later (v1 promises additive changes) changes every subject. — Define `subject` over typed fields, in the same lp form as 0.7.3's lists: `sha256hex(lp(count) ‖ per question: lp(header) ‖ lp(question) ‖ lp(multi-select flag 0/1, if the question has one) ‖ lp(option count) ‖ per option lp(label) ‖ lp(description))`, raw UTF-8, with vectors (non-ASCII, `\n` in a label, an empty description) and the same text in the hand-off.
MED  api-design.md 0.7.2b lost-phone step 2 (l.1028-1033) and the 0.7.3 routes table (l.1486-1493) — MED6 is half fixed. Step 2 lists only the per-workspace `PUT /workspaces/{ws}/phone`, leaving out the app-wide `PUT /phone {settings:false, spend:false}`. It then says "With the decisions switch off, the phone can sign nothing that runs", but from 0.7.3 the decisions switch doesn't gate `setting`, `spend` or `setreq` (l.1442-1445). Following api-design's procedure leaves app-wide spend ops (budget, capacity, mix) signable for the rest of a snatched session. Hand-off §2.1 has it right. `PUT /phone` also appears only in prose (l.1441), not in api-design's 0.7.3 routes table or its tests. — Add `PUT /phone` to step 2 and to the routes table (stop on `"*"`, req, `{settings?:false, spend?:false}`, on gives `window_only`), change the last sentence to "with all three switches off, per workspace and app-wide, the phone can sign nothing that changes anything except a pause or a self-revoke", and add tests that `PUT /phone {settings:true}` gives `window_only` and `{spend:false}` blocks an app-wide spend op at once.
LOW  api-design.md §1.6 rules (l.323) — still says "Each intent route accepts exactly one `kind`" with no exception, though §3.6 and 0.7.2b make `PUT /kill-switch` take two. The hand-off states the exception inline. — Append "(the one exception, `PUT /kill-switch`, picks the kind by body: §3.6)".
LOW  docs/ios-app-plan.md l.197 — the vectors row still says "0.7.2b adds `permission` and the chat key" (MED7 leftover). — Say "0.7.2b adds `permission`, `kill_all` and `chat_op` (with each `subject`); 0.7.3 adds `setting`, `spend`, `setreq`".

Nothing else new: the switch extension doesn't widen what an agent can do (turning it on stays a window action, as
for business workspaces today; every intent still needs the phone's key); a schedule's message is "via", so it stays
held or skipped while paused; `setreq` signs the route's `ws` for app-wide ops and checks `"*"` and the app-wide switch;
the 30-minute cap is the same in api-design §8/§9.12, hand-off §2.1/§5.1 and ios-app-plan.
NOT reviewed: dev-playbook.md and the review-log changes in the same range; text outside the diff hunks; vectors (none
yet). Design-only: no build, tests or mutations to run.

### design-072b-073-rr2: 7ec893e (diff `63f11fb..7ec893e -- docs/`): PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW
Diff-only re-review of the four rr1 findings.
- MED (answer subject) closed. `question_hash` = `sha256hex(lp(count) ‖ per question lp(header) ‖ lp(question) ‖
  lp(multi_select) ‖ lp(option count) ‖ per option lp(label) ‖ lp(description))`, built from the typed fields the phone
  decoded, never from raw bytes, with the encodings stated (decimal counts, `0`/`1` or empty, absent = empty, raw
  UTF-8). It reads the same in api-design (table, l.1077-1084) and the hand-off (§4 recipe, §5.2 table), with vectors
  (non-ASCII, `\n` in a label, an empty description) and a test against the server's rebuild. The stored question shape
  does have `multi_select` (src/mcp.rs:48). Appendix A RP-MED3 updated.
- MED (lost-phone step 2) closed. Step 2 now includes `PUT /phone {settings:false, spend:false}`, and the last sentence
  is corrected ("with all three switches off, per workspace and app-wide, … except a pause or a self-revoke"). `PUT /phone`
  is in the 0.7.3 routes table (stop on `"*"`, req, on gives `window_only`) and has tests for `{settings:true}` →
  `window_only` and `{spend:false}` blocking an app-wide spend op at once. It matches hand-off §2.1 and §6.
- LOW (§1.6 rule) closed: the one-kind rule names the `PUT /kill-switch` exception.
- LOW (ios-app-plan l.197) closed: the vectors row lists `permission`, `kill_all`, `chat_op` with subjects, and the
  0.7.3 kinds.

VERDICT: PASS-WITH-NITS

LOW  api-design.md 0.7.2b `question_hash` (l.1077-1084), atlas-handoff.md §4 — the hash is over the stored question; the need entry-text subject (and 0.7.2's `need`) is over the stored title/tldr/why. Neither doc says those fields come back unclipped from `GET …/questions` and `GET …/needs` (other bodies clip text at 8,000 bytes). If a list ever clipped one, the phone would hash the clipped text and get `stale_view` on every try. That fails closed, so it's not a security hole. — Add one line: these routes serve the hashed fields whole (an entry too big for the response cap is marked `too_long_for_phone` and answered on the PC), with a test.

Nothing else new in the diff. The token reach and scope are unchanged from rr1.
NOT reviewed: the review-log change in the same range (this log); text outside the hunks; vectors (none yet).
Design-only: no build, tests or mutations to run.

### review-072a-rr1: ce0a4dd (diff `24f3c86..ce0a4dd`, branch api-072b; 49da92c on top is WIP, not reviewed): FIX-REQUIRED, 0 HIGH, 4 MED, 3 LOW
Fresh Opus-high diff-only re-review of the fixes for 445ab9a: the typed-fingerprint Allow dialog, the UI-test guard
and the debug-home check. Built and tested in a `git archive` export of ce0a4dd under %TEMP% with its own target dir
(not in the builder's worktree).

Earlier findings:
- HIGH 1 (key path, focus moved to Allow): **closed.** Allow only submits; enrolment needs the typed text to match, and
  only `WM_KEYDOWN` with `IMO_HARDWARE` types. Moving focus no longer reaches a gate (but see MED 1, a new class).
- HIGH 2 (clickjack by moving or enabling windows): **closed.** Nothing depends on enabled state, position or focus.
- HIGH 3 (tests on the user's desktop): **closed** (06cf663, strengthened here). Window tests are `#[ignore]`, need
  `ORCH_UI_TESTS=hidden`, and `ask` panics under test unless its thread is off the input desktop. The normal suite ran
  with nothing shown.
- MED overlay (§1.8): **closed in the native dialog** (the expected fingerprint is never shown there; title, label and
  the entry's window text don't hold it). **The webview still shows it** right next to the dialog: MED 2.
- MED key-path mutation survives + silent skip: **closed.** `require_opt_in` panics instead of skipping; mutation MB
  below shows the window test drives the real typing and submit path.
- Bypass sweep: WM_CHAR, WM_IME_CHAR, WM_UNICHAR, WM_SETTEXT, WM_PASTE, EM_REPLACESEL, sent and posted WM_KEYDOWN,
  UIA Value (no pattern), MSAA `put_accValue`, BM_CLICK, UIA Invoke and IDOK: all refused (hidden-desktop test run).
  Constant-time compare of the normalised 10 characters is correct; empty never matches. No fingerprint in the window
  title or in logs added by this diff (it's a public-key fingerprint, not a secret, anyway).

VERDICT: FIX-REQUIRED

MED  src/native_allow.rs:384-385 (with :189-193, :236) — keystroke redirection, the class the removed 1.5 s delay guarded. The dialog takes the foreground and focuses the entry the moment it opens, takes hardware keys from the first message, and Enter submits. An agent that scripts the webview chooses that moment (it can run `client_enroll_begin`, paste its own bundle and send `client_enroll_confirm` with `decide`). It asks the user in chat to type a line such as `OK 1V9TD-AWNFZ` and press Enter, watches the first keystrokes (in the webview's input, or with a low-level keyboard hook), and opens the dialog. The rest of the user's real keystrokes land in the entry (dash and space are ignored), and Enter enrols its key. Reasoning only: it needs real hardware input, so it wasn't run. — Start with focus on Cancel. Ignore keys and clear `typed` until the dialog has been the active window for at least 1 s, and clear it again on every WM_ACTIVATE and entry WM_SETFOCUS. Don't let Enter submit while the entry has focus (require Tab to Allow or a click). Put the timing gate in a pure function, unit-test it, and run a mutation that removes it.
MED  ui/app.js:4132 (and :4153, :4158) — the honest pairing view shows the expected fingerprint ("Check that X shows this fingerprint for its own key: …") beside the native dialog. That teaches the user to copy it off the PC screen, which is the source the typed design is meant to rule out (the commit says it "can't be copied off the screen"). With an in-model agent that swaps the pasted bundle in the webview, a user who copies from the webview enrols the agent's key. — For phone pairings, don't show the fingerprint. Say "Next, type the fingerprint your phone shows into the Orchestrator window that opens." Rename "It matches: Allow" (e.g. "Continue") and fix the stale toast "press Allow there yourself".
MED  docs/api-design.md §1.3 step 5 (l.186-202), §1.8 (l.379-381), X1 (l.1012); src/native_allow.rs:12-14 — the design still describes the subclassed Allow button, Cancel as default and the 1.5 s delay, and §1.8 still calls "refusing every non-hardware press + comparing" the whole guarantee. It would mislead the red team. (The handoff already plans this; it must land before ship.) Also state the limit honestly. Microsoft documents that `IMO_HARDWARE` also covers input "injected into the message queue by an application that has the UIAccess attribute", and public research reports a same-user route to a UIAccess token. So the module comment's "SendInput (`IMO_INJECTED`) … never type anything" is not true for every SendInput. Likewise, a same-user process can write orchestrator.exe's memory (no process DACL hardening found). Pre-existing (`hardware()` is unchanged since 445ab9a), and not verified here: doing so needs input on the user's desktop. — Rewrite §1.3 step 5, §1.8 and X1 for the typed design. Add to §1.8: the dialog stops agents that can't run native code against the session (UIAccess-token input, process memory), not those that can. Fix the module comment. Ask the red team to try the UIAccess route.
MED  src/native_allow.rs:58 — `Handles.cancel` is now dead: nothing reads it (the old Enter test used it; `main.rs` passes `|_| {}`). Dead code is MED by the playbook. — Remove the field, or use it in a test.
LOW  src/native_allow.rs:164-168 — `hardware()` checks only `originId`. Microsoft's note says `deviceType` is IMDT_UNAVAILABLE while SendMessage-delivered input is processed, and says nothing about `originId`. If `originId` stayed stale from the last hardware message (a mouse move over the dialog), a cross-process `SendMessage(WM_KEYDOWN)` would type. The hidden-desktop test can't tell, because there's no earlier hardware input. Unproven. — In the entry's WM_KEYDOWN, also require `deviceType == IMDT_KEYBOARD` (`accepts` takes both), with a unit case and a mutation.
LOW  src/native_allow.rs:322 — the test guard only asks "thread desktop ≠ input desktop". A test thread on `Default` passes whenever the input desktop is briefly something else that `OpenInputDesktop` can open. — Also refuse when the thread's desktop is `Default` (or require the test's own name prefix).
LOW  src/config.rs:202 — `same_dir` compares strings, so `…\Orchestrator\.`, `..` segments, 8.3 names or `\\?\` get past the debug-home check. It's a speed bump, so LOW. — Compare `std::fs::canonicalize` results when both paths exist.
(Note, not counted: with a CJK IME on, keys arrive as VK_PROCESSKEY and nothing types, with no hint. Consider `ImmAssociateContext(entry, null)`.)

Mutations (run by this reviewer in the export, each restored after, `cargo test native_allow -- --include-ignored`
with ORCH_UI_TESTS=hidden): MA `accepts` as a denylist (`!= IMO_INJECTED`): killed by only_hardware_input_is_accepted and
the window test. MB `hardware()` ignores the origin: killed by the window test, which enrolled (proves the test drives
the real path). MC `typed_matches` without the length check: killed (empty matched empty). MD opt-in accepts any value:
killed. **4 of 4 killed.** The builder's 20 weren't re-run one by one.
tests: export of ce0a4dd: `cargo test native_allow` + `debug_home`: 9 passed, 0 failed, 3 ignored; `ORCH_UI_TESTS=hidden
cargo test native_allow::tests -- --ignored --test-threads=1`: 3 passed (hidden desktop, nothing shown).
clippy: `cargo clippy --all-targets -- -D warnings` fails with 60 errors across the repo (clippy 1.99). None are on lines
this diff added: native_allow.rs:222 `DrawFocusRect(&mut f)` is unchanged context. Pre-existing, not counted here.
NOT reviewed or run: the full `cargo test`; real hardware typing; the UIAccess route; the stale-origin question (both
need input on the user's desktop); tests/allow_attack.ps1 was read, not run on its own; 49da92c.

## Recurring bug patterns
Look here first.
- A safety-critical action reachable over HTTP or MCP instead of wry IPC only.
- Checks done after the body is read, or no per-route body cap.
- Tests that hit a fake path instead of the real router and guard (and no mutation check).
- Duplicated or dead code (MED or higher).
- Native UI guards that trust window state another same-user process can change (enabled, position, focus).
- Tests that drive the real desktop (SendInput, SetCursorPos, topmost windows): never on the user's input desktop.
- Signed strings that leave out a value the phone shows (a target, the question text, an epoch): check every field on
  the card against the field list.
- A guard or switch that exists only for one workspace kind, then gets reused for features that run in every kind.
- A confirm dialog that takes focus and accepts keys the moment an attacker-timed event opens it (keystroke
  redirection); and an honest UI that shows the value the user should read off another device.

## HANDOFF
Rewritten by each reviewer on rotation: pending queue in order, open findings, tips.
- Pending: a diff-only re-review of the 445ab9a fixes (the native Allow dialog and its tests); a34ab92, 473163b and
  26732f3 haven't been reviewed in this log yet. Design-072b-073 was re-reviewed (rr1, 7b2e58a+63f11fb):
  FIX-REQUIRED on two MEDs (the `answer` subject's encoding, api-design's lost-phone step 2 and `PUT /phone` row) and two
  LOWs; rr2 (7ec893e) closed all four: PASS-WITH-NITS, one LOW (hashed question/entry fields served unclipped) for
  the next docs commit. The design is cleared for the 0.7.2b/0.7.3 build; each build still gets its own code review.
- review-072a-rr1 (ce0a4dd): the three dialog HIGHs, the overlay in the dialog and the key-path MED are closed.
  FIX-REQUIRED on 4 MED (keystroke redirection on open, the webview shows the fingerprint, stale §1.3/§1.8 plus the
  UIAccess limit, dead `Handles.cancel`) and 3 LOW. Next: a diff-only re-review of the fix commit. Review-072a's MED
  dup code and LOWs are being fixed in 49da92c (WIP, unreviewed).
- Tip: don't run the native_allow tests on the user's desktop; check that they're #[ignore]d or on their own desktop.
