# Review log: api

- 2026-12-01 | needs-all-ws-chain (bookkeeping, see sections rr1/rr2) | 958ea92+f0dce68+9671c62+7fe5e9c | PASS-WITH-NITS | 958ea92 PASS-WITH-NITS; f0dce68+9671c62 FIX-REQUIRED (1 MED), closed by 7fe5e9c, whose diff-only re-review is PASS-WITH-NITS. The merge 5238589 has no PASS line of its own.

- 2026-12-01 | flake-meta-auth-chain (bookkeeping, see sections 889d4cc and ba92c5e) | 889d4cc+ba92c5e | PASS-WITH-NITS | 889d4cc FIX-REQUIRED (1 MED, +5 bound uncovered), fixed by ba92c5e whose diff-only re-review is PASS-WITH-NITS. The merge db9bd9c has no review of its own.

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
- 2026-11-29 | design-072b-073 | 782cd60 | FIX-REQUIRED | design only (api-design rev 3, phone-client-protocol.md, ios-app-plan.md). HIGH phone-decisions switch is business-only in code, so every 0.7.2b "you" chat, chat_op and permission intent in a development workspace is decisions_off forever (api-design 0.7.2b chat_op, §1.6 step 5; src/app/v1_intents_app.rs:41). 6 MED: PUT /kill-switch takes two kinds against the one-kind rule; setreq doesn't sign target; chat_op answer/need_answer don't bind the question or entry text; "tab locks when left" written as "leaves the app"; no rule that each signature needs a tap on its own card, or that the session LAContext is the tab's only; no lost-phone procedure. 1 MED stale ios-app-plan (orch_v1_key, M3 reuse 0, chat key, legacy kept). 11 LOW. Shared token: nothing new reachable. Not built or run (design review). Details below.
- 2026-11-29 | design-072b-073-rr1 | 7b2e58a+63f11fb | FIX-REQUIRED | diff-only re-review of the fixes for 782cd60. Closed: HIGH, MED1, MED2 (vector deferred to the 0.7.3 build on purpose), MED3 for need_answer and edit, MED4 (the orchestrator's call: tab leave + 15 min without input, recorded as relayed), MED5, MED7 except one row, LOW1-11. Open: MED new, from the MED3 fix: the `answer` subject hashes "the questions JSON exactly as served", which the phone can't rebuild from parsed JSON (api-design l.1063, handoff l.185, l.241); MED6 partial: api-design's lost-phone step 2 leaves out the app-wide `PUT /phone` and says decisions off means "the phone can sign nothing that runs", untrue from 0.7.3 (l.1028-1033), and `PUT /phone` isn't in the 0.7.3 routes table (l.1486-1493). 2 LOW. 30-min cap consistent in all three docs. Design only, nothing run. Details below.
- 2026-11-29 | design-072b-073-rr2 | 782cd60+7b2e58a+63f11fb+7ec893e | PASS-WITH-NITS | diff-only re-review of 7ec893e: both rr1 MEDs and both LOWs closed (question_hash over typed fields in both docs with vectors and a test; app-wide PUT /phone in lost-phone step 2, the 0.7.3 routes table and tests, with the corrected sentence; §1.6 exception; ios-app-plan vectors row). 1 LOW nit: say that question_hash and the need entry-text hash are over the full stored fields, which GET …/questions and …/needs serve unclipped. Design cleared for the 0.7.2b/0.7.3 build. Design only, nothing run.
- 2026-11-29 | review-072a-rr1 | ce0a4dd | FIX-REQUIRED | diff-only re-review of the 445ab9a fixes (typed-fingerprint Allow). Closed: HIGH 1 key path, HIGH 2 clickjack, HIGH 3 tests on the desktop, overlay MED in the dialog, key-path mutation MED. New: MED keystroke redirection on open (focus on entry, no delay, Enter submits; native_allow.rs:384-385); MED webview still shows the fingerprint (ui/app.js:4132); MED stale api-design §1.3/§1.8/X1 and the UIAccess-hardware limit unstated (native_allow.rs:12-14); MED dead Handles.cancel (native_allow.rs:58); 3 LOW (deviceType not checked, test guard vs Default desktop, same_dir not canonical). Mutations run: 4 of 4 killed. Hidden-desktop tests run: 3 passed.
- 2026-11-29 | review-072a-rr2 | 49da92c+4a5bf4b+4176c40+1bc857d | FIX-REQUIRED | fresh Opus-high review of the rr1 fixes (4176c40+1bc857d) and the never-reviewed 445ab9a MED/LOW fixes (49da92c+4a5bf4b). Closed: all 7 rr1 findings except one part of MED 1, and every 445ab9a HIGH, MED and LOW (attachment swap accepted as a documented limit). New: MED the redirection fix and its docs say a dictated line "gets it nothing" and "you click Allow", but any process can move real focus into the entry and press Allow, so after the 1 s gate the user's own keystrokes are enough (shown with a hidden-desktop probe; api-design.md:422, :214, CHANGELOG.md:15-16, native_allow.rs:19-23, :234); LOW InvalidateRect(NULL) repaints the whole desktop (native_allow.rs:187-191). Mutations run: 8 of 8 killed. Hidden-desktop tests: 5 passed. Full cargo test: 234 passed, 0 failed, 5 ignored.
- 2026-11-29 | review-072a-rr3 | 2cda025+0935860 | FIX-REQUIRED | diff-only re-review of 2cda025 and the main merge. Closed: the rr2 MED for programmatic presses (Allow is its own class and acts only on its own hardware mouse/touchpad down+up; moves clear the entry; posted clicks don't focus the entry; posted pointer, NC and double-click messages submit nothing, probed) and the rr2 LOW. Touchpad is safe. The §1.6 merge loses nothing from either side. New: MED a click-through topmost overlay from another process covers the dialog without resetting anything, and hit-testing still lands on Allow, so the user types a dictated code and clicks a fake button without seeing the dialog (shown on a hidden desktop; native_allow.rs:214, :395, api-design.md:455). Fix: treat being covered like being moved. Mutations run: 4 of 4 killed. Hidden-desktop tests: 5 passed. Full cargo test: 244 passed, 0 failed, 5 ignored.
- 2026-11-29 | review-072a-rr4 | 4cb70db+8edf76c+70c550a+1b9e996+26ff1e5+266de3a | PASS-WITH-NITS | diff-only re-review of the overlay fix (70c550a), the default-OFF flag (1b9e996), its revert (266de3a) and the main merge (4cb70db). The rr3 MED is closed: another process's overlay, the dialog SetParent'd under another process's window (probed), a cover dropped at the click (quiet second) and WM_SETTEXT on the title, warning or status are all caught; cloaked windows don't count, by design. MED 1b9e996 dead in production, and not a defence because a scripted webview can call `settings_user`: closed by 266de3a, an exact revert (checked). 3 LOW: another process's child window inside the dialog isn't counted as a cover (native_allow.rs:315, api-design §1.8 overclaim; same effect as the documented pixel limit); mutation R3 survives (a hidden status line is untested); M20 accepted. Mutations: 3 of 4 killed. Hidden-desktop tests: 19 passed. Full cargo test at 266de3a: 246 passed, 0 failed, 7 ignored. Still to review before 0.7.2 can ship: a34ab92, 473163b, 26732f3.
- 2026-11-29 | review-072-sse | a34ab92+473163b+26732f3 | FIX-REQUIRED | fresh Opus-high review of the three never-reviewed 0.7.2 commits, at api-072b HEAD 6c1163e (none of a34ab92's files changed since). 3 MED, all in a34ab92: (1) a stream with `?types=turn_delta` never runs the flush, because `turn_ended` is filtered out before it, so each turn's last (longest secret - 1) bytes are never sent (shown: a short turn arrives as empty deltas) (v1_events.rs:203-216); (2) the 64-turn cap `clear()`s a turn that's mid-secret, and the secret's second half goes out in clear: shown through the real router with types=turn_delta after 64 turns (20 of 40 token chars leaked) (v1_events.rs:139-141); (3) the builder's tests call DeltaScrub directly: 4 of 6 reviewer mutations survive them (no push, no flush, key without ws, escaped length dropped). Workspace isolation OK (per-stream state, key includes ws, grants unchanged; C4 holds). 473163b: no XSS (textContent only), nothing new to the shared token, the ref signer matches the spec table and all 16 intent vectors (5 of 5 mutations killed). 5 LOW. Pre-existing sibling (not counted): the shared-token /ws feed gets per-chunk redaction only. Full cargo test: 246 passed, 0 failed, 7 ignored. No combined PASS line: 0.7.2 isn't releasable yet.
- 2026-11-29 | review-072-sse-rr1 | 168b45d+bc950e1+f625389 | PASS-WITH-NITS | diff-only re-review of the fixes for review-072-sse (`6c1163e..f625389`). All 3 MEDs and all 5 LOWs are closed: the type filter now runs after the scrubber; LRU eviction plus a fail-closed drop on a gap, a mid-way join or a lag; 6 end-to-end SSE tests through the real router and hub cover P1–P6; ref signer, vectors (20), doc comment and pairing `keep` fixed. Eviction and gap rules held against every attempt to break them. 3 LOW: M13 (no `lagged()` call) survives the committed tests, and the handoff's claim that it can't leak is wrong: a lag that loses a turn's last delta, followed by its turn_ended, would flush the token's start; reviewer probe P7 (a real, deterministic lag) shows it and kills M13; the code is correct. R2 (the flush ignores `?types=`) survives, no leak. The docs say the reply "arrives as message_created", which carries no text. Mutations (reviewer): 4 run, 3 killed by the committed tests, plus M13 killed by P7. Full cargo test at f625389: 253 passed, 0 failed, 7 ignored.
- 2026-11-29 | review-072-pass | 445ab9a+a34ab92+473163b+26732f3+06cf663+24f3c86+ce0a4dd+49da92c+4a5bf4b+c12ae2d+4176c40+1bc857d+c3c1fb4+2cda025+0935860+6b4de20+8edf76c+4cb70db+70c550a+1b9e996+26ff1e5+266de3a+6c1163e+168b45d+bc950e1+f625389 | PASS | combined line for every 0.7.2 commit (main and api-072b up to f625389), cleared by review-072a…rr4, review-072-sse and review-072-sse-rr1. Open: the LOWs listed in those reviews. Not part of this PASS: the ws-redact branch (shared-token /ws per-chunk redaction and a clip-before-redact leak in events.rs translate()), which gets its own review.
- 2026-11-29 | design-073-qr | 5216464 | FIX-REQUIRED | design only (api-design §1.3 step 7 Replace, new §1.3.1 QR pairing, 0.7.3 build; phone-client-protocol §2; ios-app-plan). the companion app's two answers hold: the key order is right, and the route needs no agent-readable secret. No path enrols a key without the typed fingerprint, and capture exclusion fails closed. 2 MED: (1) the first valid bundle closes the QR window and the native window says "Your phone scanned the code" whoever posted it, so an agent that read the code and posts first is never burned (the phone can't scan a closed window) and the PC vouches for the agent's bundle; the "burned by your phone's scan" and "a leak is detected" claims (also given to the companion app's red team) are false for that order, and "code forgotten" contradicts the burn check (api-design l.315, l.350-352, l.463-466, l.485; phone-client-protocol l.122-124); (2) the app-wide 20/min limit lets any local process with no code fill the bucket, so the real companion's post gets 429 for every offer: QR pairing blocked indefinitely without the code (api-design l.418-420, l.488). 8 LOW. Design only, nothing built or run. Details below.
- 2026-11-29 | design-073-qr-rr1 | 5216464+f0a32e6 | PASS-WITH-NITS | diff-only re-review of f0a32e6 (`git diff 5216464..f0a32e6 -- docs/api-design.md docs/phone-client-protocol.md docs/ios-app-plan.md`). Both MEDs and all 8 LOWs are closed. MED 1: the window says "A device answered this code…", never "your phone"; the challenge is kept until the pairing ends, with a mutation test; the claims are corrected in both docs. MED 2: no rate limit on bundles that verify, 2 concurrent checks, `503` after 2 s, only failures counted. No new guessing gap: a guess that succeeds only gets a bundle held, which is the code holder's case and enrols nothing. 3 LOW: a flood above the verify rate still delays the real bundle while it lasts, and requests waiting for a slot aren't capped, so "never locks you out" and "within a few 503 retries" overclaim (api-design l.455-458, l.569; phone-client-protocol l.113); the guess estimate is 2× low, since a failed `pop_r` costs one verify (l.462-464, still about 1 in 2^27); the manual-code normalisation order is unstated: the `ORCH` prefix contains `O`, and `0RCH` is valid Crockford (l.510; phone-client-protocol l.66). **The QR design is frozen for the companion app** (phone-client-protocol §2 at f0a32e6). The nits change no route, answer or key order; the normalisation one is settled by the `qr_line` vectors. Design only, nothing run.
- 2026-11-29 | review-072b2-s1 | 3ffe5f8+4ad6882+e70ff35+3aaf02f | FIX-REQUIRED | fresh Opus-high review of 0.7.2b slice 1 (branch api-072b2 at 3aaf02f; 61b9606 is a main merge and not reviewed). 0 HIGH, 3 MED, 6 LOW. MED 1, cross-kind: `POST …/needs/{id}/%61nswer` misses the literal `answer` row, because literal path segments are compared undecoded, and lands on the `{action}` row (kind `need` only, action decoded to `answer`). A `need` answer on a NON-alert entry then runs, from a client with no `chat` scope. The intent doesn't sign the target, so a relay can rewrite the path (probe P1: 401 on `/answer`, 200 on `/%61nswer`, entry done; v1_intents.rs:167, :350; v1.rs:172). MED 2, design gap the code follows: chat_op `need_answer` signs only title/tldr/why, which for an ask_user entry is just the question title. So the options, descriptions and other questions of the same live question, which `/questions/{id}/answer` binds with question_hash, are bound by nothing on the needs route (probe P2; v1b_app.rs:247-258; api-design l.1509). MED 3, duplicated rule: `PERMISSION_PREVIEW_MAX` and `redact(&full).len() >` re-derive events::clip's cut, and they drifted once already (4ad6882) (v1b_app.rs:17, :40). 6 LOW: the "you" handoff in a paused workspace answers `sent` but waits in the queue (P3); the chat-scope rule is untested for answer, edit and need_answer (R5 and R6 survive); the in-lock resume-set re-check is untested (R1 survives); `window_only` for non-text question fields is untested (R8 survives); `too_long_for_phone` is listed when either size is too big, but each intent checks only one; ref_signer takes falsy non-list `options` as none. Held: no shared-token path; the switch goes on only over IPC as the window; decisions (a) and (b) are as decided apart from MED 1; replay and stale handling are right; question_hash is over the fields served. Tests at 3aaf02f (export): 300 passed, 0 failed, 7 ignored. ref_signer check OK (30 intent vectors). Reviewer mutations: 4 of 8 killed. Details below.
- 2026-11-29 | review-072b2-s1-rr1 | d393c93+ebd17cd+db50e77+0a88d60+95396f6+58d2e2e+5d10b7d+c313010+3cba218+7cf2aad+cdd75c1 | PASS-WITH-NITS | diff-only re-review of the fixes (`d393c93..cdd75c1`; d393c93 is a clean main merge that adds only this log). All 3 MEDs and all 6 LOWs are closed. MED 1: fixed path words are compared percent-decoded, and the `{action}` row refuses `answer`; probe P1 now gives 401 and the entry stays open. MED 2: as the orchestrator decided, an entry that carries questions gives `409 use_questions_route` on the needs route (malformed counts as carrying them), and the docs say so; P2 gives 409 and the agent gets nothing. MED 3: one rule, `events::clip_cut`. LOW 1: a signed handoff, and the resume turn after it, run in a paused workspace (`paused_ok`); the window's handoff still waits there; P3: queue empty. LOWs 2-6 are tested or fixed. F2 surviving is acceptable defence in depth: removing F1 and F2 together (R11) is killed. 2 LOW nits: R9 (the resume turn loses `paused_ok`) survives, and R10 (malformed `questions` taken as none) survives; both fail safe. Still open from the design: 0.7.2 `need` on an alert that carries questions (api-design 0.7.2b, for 0.7.3). Tests at cdd75c1 (export): 308 passed, 0 failed, 7 ignored. ref_signer check OK. Reviewer mutations: R1, R5, R6, R8, R11 killed; R9, R10 survive (5 of 7). Details below.
- 2026-11-29 | review-072b2-s1-pass | 3ffe5f8+e70ff35+61b9606+4ad6882+3aaf02f+d393c93+ebd17cd+db50e77+0a88d60+95396f6+58d2e2e+5d10b7d+c313010+3cba218+7cf2aad+cdd75c1 | PASS | combined line for 0.7.2b slice 1, every first-parent commit from 3ffe5f8 to cdd75c1 on api-072b2, cleared by review-072b2-s1 and review-072b2-s1-rr1. The two merges (61b9606, d393c93) carry no conflict edits (`git show --cc` is empty); the main commits they bring in are cleared in their own lines. Open: the 2 rr1 LOW nits and the alert-with-questions LOW for 0.7.3.
- 2026-11-29 | review-072b2-s2a | c0a121b+d243ebd+f6903eb+7376b2c+b0be664+dda144f+e3c8c93+0ddefdd+c187889+381dbc6+0fad29f+66fdc4a+6ed2d85 | FIX-REQUIRED | fresh Opus-high early review of 0.7.2b slice 2 part 1 (branch api-072b2-s2 at 6ed2d85, from a `git archive`; the merge's cdd75c1 side excluded, cleared in review-072b2-s1-pass). 0 HIGH, 4 MED, 3 LOW. MED 1: `taint::mark` skips any object that already has a `tainted` key, and agent-written JSON (ask_user questions and options) is served as stored, so an agent that adds `"tainted": []` gets its question, header and labels served unlisted (probe P1; taint.rs:67). MED 2: origin `you` is given to agent text. `tell_agent` sends app notes that quote agent text (Needs you titles, step text, question text) to the thread as sender "you", served `origin: "you"`, `tainted: false` (probe P2; needs_app.rs:416, events.rs:515). Imported Claude Code turns are stored as "you" too (claude_projects.rs:389), and the agent tool `resume_past_session` imports them (read, not run). MED 3: a phone paired before 0.7.2b keeps `chat_intent_only` off after the upgrade (serde default false, no CLIENT_CHAT_INTENT record), so its read_key still chats by request auth (probe P3: 200 held; clients_app.rs:179-186). MED 4, duplicated code: `DeltaScrub::push`/`flush` now copy `TurnScrub::push`/`end` line for line, including the new context/skip logic: two copies of a secret-holding scrubber (v1_events.rs:152-198 vs events.rs:422-480). 3 LOW: design says each decision function takes its own `ClientProof<Intent<Kind>>`, but the build has two types (api-design.md:1595-1597); the compile-fail check misses a widening method on the chat proof (X7 survives; v1b2_tests.rs:214); the instance.json retry thread can land its rename after quit's remove_file, leaving the last port and token on disk (main.rs:834-852, :1086). Held: the probe fix (unknown, unverified, no sign_key, revoked or live with a bad signature give identical bodies; revoked and stale come only after a valid signature; revoked ids drain the unknown-id bucket; revoked grants act like live ones before the signature, so no revoked-vs-live oracle beyond the accepted 0.7.3 residual); `ClientProof<Chat>` is built only in auth.rs, and the compile-fail test passes; no shared-token path to v1 chat; `chat_intent_only` is set only through the WindowSeal IPC; instance.json is never written in place. Tests at 6ed2d85 (export, own target): 326 passed, 0 failed, 8 ignored; chat_proof_compile_fail (--ignored) passed. ref_signer check OK. Mutations: reviewer X1-X7, 5 of 7 killed (X3 equivalent, X7 is LOW 2); builder S1 S5 S6 O5 R1 R2 T3 re-run, 7 of 7 killed. Clippy: 51 errors, none on a line in this range. Details below.
- 2026-11-29 | review-072b2-s2b | 2cbf8d5+1878b4a+708c891+383efaa+14ec1ec+28a2390+52e29cd+c52ddc4+e5c2f74+ef775ff+b8e23d1+5a42b8d+629bff3+ab3be38+4f3df15+52abfb6+aea8281 | FIX-REQUIRED | fresh Opus-high review of the rest of 0.7.2b slice 2 (branch api-072b2-s2, 6ed2d85..aea8281, from a `git archive` of aea8281 with its own target dir). 0 HIGH, 3 MED, 5 LOW. MED 1: Claude Code turns imported before 0.7.2b are stored as sender "you" with `imported: true`, and `origin_of` ignores `imported`, so after the upgrade they are served `origin: "you"`, `tainted: false` (probe RP5; events.rs:541). The 28a2390 fix only changes new imports; s2a MED 2 asked to map `imported` to agent. MED 2: the reply to a thread create (`POST …/threads` by request auth, and chat_op `thread_create`) serves the raw thread row, with `cwd` and `workspace` as PC paths, against the decision that no v1 body carries a path outside hashed queue attachments (probe RP7: 201 with both paths; v1_writes.rs:302, v1_intents.rs:624). The paths test scans GET routes only. MED 3: event-stream events have no size bound. `item_created` carries the whole queue item, so a 900 KiB payload gave a 922,211-byte SSE event, over `RESPONSE_CAP` (probe RP4; v1_events.rs:233, app.rs:5053). phone-client-protocol §9 still tells the companion app "never over 64 KiB" (phone-client-protocol.md:554), and api-design says events are bounded by 8,000-byte field clips (api-design.md:2002), which the stream doesn't apply. 5 LOW: the queue attachment route serves any file an agent named, or a link in a drop dir, with no handle checks (pre-existing, now on `serve_range`; v1_routes.rs:501, v1_media.rs:221); `serve_range` underflows `end` when the file shrank after the open (v1_media.rs:336); no test separates the config dir from the data dir (R1 survives); no test fetches media or message text of another workspace's thread (R7 survives the builder's suite, killed by reviewer probe RP6); the ClientProof literal scan misses `Self { … }` in `impl ClientProof` (R9 survives; api/mod.rs:258-315). Held: media ids resolve only through the thread's own transcript; the handle checks (reparse point, one hard link, final path equal to the stored path, data and config dirs except a direct child of media or uploads) are right and TOCTOU-free (reads use the checked handle); a range can't read outside the file; uploads are written only as `uploads\u_<id>.<ext>` with `create_new`, the name never used; upload ids attach only for their client and workspace; `taint::mark` trusts no incoming key except at the server's message slots; app notes are `app-note`; the migration covers every unrevoked phone or sign_key client with no record and writes one record; DeltaScrub is a thin wrapper on TurnScrub; `/state` takes Needs you, queue, threads, schedules, spend and pauses from its own workspace; `/state` and `/snapshot` caps, `max_bytes` paging and the router cap check hold on every JSON body; the media folder exception is fine (judged below). Probes P1-P3 from s2a re-run: all three hold now. Tests at aea8281 (export, own target): 347 passed, 0 failed, 8 ignored. ref_signer check OK (3 v1, 30 intent, 2 question_hash, 3 resumes_hash vectors). Reviewer mutations R1-R9: 6 of 9 killed (R1, R7, R9 survive: LOW 3, 4, 5). Clippy: 50 error lines, none on a changed line. Details below.
- 2026-11-30 | review-072b2-s2b-rr1 | 1053fde+04f27f6+eff1b16+9119319+3611ed1+6a76ecb+1ff186c+65bba2b+b2238a8+170f127+2674e37+ecb441c | PASS-WITH-NITS | diff-only re-review of the fixes for review-072b2-s2b (`aea8281..ecb441c`, branch api-072b2-s2, from a `git archive` of ecb441c with its own target dir). All 3 MEDs and all 5 LOWs are closed. MED 1: `origin_of` serves anything `imported` (any value but false/null) as agent. Probe RP5 through the router: a legacy `{sender: you, imported: true}` turn is `origin: agent`, `tainted: true` (so is `imported: "yes"`), and a typed one stays `you`. MED 2: both thread-create replies go through `served_row`. RP7: 201, `workspace` is the id, no path. The new paths test covers the replies to create, send, handoff, decide, revise, done and inbox. MED 3: `v1_events::frame` clips every string over 8,000 bytes (scrubbed first), marks an oversized `item_created` item `too_large` (fail closed when the store no longer has it), and replaces an event still over 768 KiB with `resync`. RP4: the 900 KiB item's event is 8,774 bytes, a 2 MB `needs_you` tldr 8,144 bytes, and a 200 x 7,999-byte `digest` became `resync`. Both doc lines are fixed. LOWs 1-5 are fixed or tested. RP6: B's media, thumbnail, text, message list and a percent-encoded thread name, all through A's path, are 404. 1 new LOW: the ClientProof scan misses a `Self { … }` written in a `macro_rules!` body outside the impl and called from `impl ClientProof` (mutation O6 compiles and survives; api/mod.rs:298-315). 170f127's allowlist entry is honest (raw file bytes, cut only at the file's current end). LOW 1 does change released 0.7.2 behaviour on the v1 attachment route; it is documented (details below). Tests at ecb441c (export): 353 passed, 0 failed, 8 ignored. ref_signer check OK. Mutations: R1, R7 and R9 are killed by the committed tests; reviewer mutations O1-O8: 7 of 8 killed (O6 survives). Clippy: no warning on a changed line. Details below.
- 2026-11-30 | review-072b2-pass | 3ffe5f8+e70ff35+61b9606+4ad6882+3aaf02f+d393c93+ebd17cd+db50e77+0a88d60+95396f6+58d2e2e+5d10b7d+c313010+3cba218+7cf2aad+cdd75c1+c0a121b+d243ebd+f6903eb+7376b2c+b0be664+dda144f+e3c8c93+0ddefdd+c187889+381dbc6+0fad29f+66fdc4a+6ed2d85+2cbf8d5+1878b4a+708c891+383efaa+14ec1ec+28a2390+52e29cd+c52ddc4+e5c2f74+ef775ff+b8e23d1+5a42b8d+629bff3+ab3be38+4f3df15+52abfb6+aea8281+1053fde+04f27f6+eff1b16+9119319+3611ed1+6a76ecb+1ff186c+65bba2b+b2238a8+170f127+2674e37+ecb441c | PASS | combined line for all of 0.7.2b. Slice 1: every first-parent commit 3ffe5f8..cdd75c1 on api-072b2, cleared by review-072b2-s1, -s1-rr1 and -s1-pass. Slice 2: every first-parent commit c0a121b..ecb441c on api-072b2-s2, fixes and docs included, cleared by review-072b2-s2a, -s2b and -s2b-rr1. Merges: 61b9606 and d393c93 carry no conflict edits. d243ebd's conflict edits are checked: the module list in api/mod.rs and `handoff_as(key, you.is_some())` in v1b_app.rs (the same in docs/qa/mutate-072b2-fixes.py). Main commits that the merges bring in are cleared in their own logs. Not cleared here: the four landed ws-redact code commits (listed in review-log-app.md's app-wsredact-3 landing line) are on no PASS line under their new hashes (review-log-app.md's landing line says `landed`), so tools/release-check.ps1 will refuse them until the app log gets a rebase-match line. Open: the rr1 LOW (O6), the s1-rr1 nits, the alert-with-questions LOW for 0.7.3, and the legacy business feed's event size (0.7.3).
- 2026-11-30 | release-072b-merge | aaad90f (merge main into api-072b2-s2) | PASS | docs-only merge rule: `git diff-tree -r --name-only aaad90f^1 aaad90f` lists only docs/review-log-api.md, docs/review-log-app.md, docs/api-design.md, docs/phone-client-protocol.md (main's docs-only commits); no src/ conflicts. Release bookkeeping, no new review.
- 2026-11-30 | release-072b-bump | a0f4075 (version 0.7.2-1) | PASS | mechanical: version strings in Cargo.toml, installer/Cargo.toml and both lockfiles, plus the CHANGELOG entry; diff checked by the release owner (`git show a0f4075 --stat`: 5 files, no src/ or ui/). src/updates.rs parse gives [0,7,2,1], above 0.7.2 and below 0.7.3.
- 2026-12-02 | review-073c | c531e16+bea9e9f+93158b2+cc24132+192b761+9b79f01 | FIX-REQUIRED | Fresh Opus high. 0 HIGH, 2 MED, 3 LOW. Hash-version confusion is closed: hash_v is server-side only (no request field sets it, queue_add pins 4), and the `v4` marker separates v3 from v4 (a v3 hash on a v4 item gets 409 stale_view). The 409 old_hash_version check returns before the hash compare. Vectors 1-6 are byte-identical (numstat 59/0, the six pinned hashes kept). No v1 body or event serves an attachment path (unpath has no exception; item_created's objects lose `path`). No assertion was weakened (the paths test is stricter). MED 1 src/app/v1_intents_app.rs:116: the revise path's old_hash_version guard has no test. Mutation R2 (delete that call) SURVIVES: 144 api:: tests passed. The notes and design doc both promise this 409. Fix: add a v3+attachment revise case. MED 2 src/queue.rs:149 (attachment_name) duplicates src/business.rs:143 (attachment_info computes the name inline). The served name and the hashed name must stay the same, so attachment_info should call queue::attachment_name. LOW 1 src/business.rs:148: the comment "The full path is part of the payload_hash" is stale for hash_v 4. LOW 2 src/mcp.rs:1279-1290 + src/app.rs:4770: one item can carry two attachments with the same file name. v4 hashes both, but the name route serves only the first, so a phone that recomputes refuses: fail-closed, but the item can't be decided from a phone. Refuse duplicate names in queue_item. LOW 3 src/api/mod.rs:322,327: the text scan can be beaten by token spacing (`Self /**/ {`, `macro_rules !`). Accepted as a lint, not an adversarial guard. Mutations (orch-073c-scratch/mutate_review.py): C1 alone with the macro ban off is killed by the new Self check (mod.rs:324). R1 (hash_v < 4 changed to < 3 in old_hash_version) is killed by a_signed_decisionâ€¦ R2 survives (MED 1). The builder's 14 were not re-run. Full suite not re-run by me: the R2 run's 144 api:: tests passed on the mutated tree.
- 2026-12-02 | rereview-073c | 8c3362e 1d93124 20250f0 | PASS | Fresh Opus high, diff-only c518d09..20250f0. 0 HIGH, 0 MED, 0 LOW. MED 1 fixed: revise test drives a hash_v 3 item with an attachment to 409 old_hash_version and asserts nothing drafted; R1 (drop the 2nd old_hash_version call, v1_intents_app.rs:116) killed by revisions_are_signed... MED 2 fixed: business.rs:144 calls queue::attachment_name, the same expression as the old inline code, so served names are byte-identical; queue.rs and vectors untouched in the range (vectors 7-9 unchanged; api_vectors + hash_v4/v3 tests pass). LOW 1 fixed (comment now says legacy path, v2/3 hash it, v4 hashes name). LOW 2 fixed: queue_add (app.rs:5702-5707) refuses duplicate names first, before the store lock, so fail-closed with no partial write; the only attachment-bearing caller is mcp queue_item; internal callers pass vec![]. D1 killed by a_queue_item_with_two_attachments_of_one_name_is_refused. LOW 3 documented as accepted in api-0.7.3-cleanup-notes.md. Ran this turn: mutate.py R1 D1 (both killed, tree restored clean); 7 targeted tests passed on the clean tree. Full suite not re-run by me.
- 2026-12-02 | review-073b-qr | 81831f2 | FIX-REQUIRED | fresh Opus high (pairing). 0 HIGH, 1 MED (no test ties the app's real pairing line to the qr_line rule; the valid lines are typed in, clients_app.rs:384,:398), 5 LOW. Vectors otherwise generated by code (manual_shown from native_qr::manual_code, manual_typed from the reference reader, file == generator). Notes match the code and design §1.3.1. Nothing setup-specific (generic "companion app" naming). Mutations: 9 run, 7 killed (3 builder, 4 own); the 64 cap and the part count each survive alone.
- 2026-12-02 | review-073b-q | c838ad4+81107f8+dbab397 | FIX-REQUIRED | fresh Opus high (pairing). 0 HIGH, 1 MED (no source-scan guard keeps src/api, home of the new pre-auth route, from calling the window-only pairing fns; mcp.rs:1421, v1_routes.rs:689), 4 LOW. Replace, the route and the QR window otherwise match §1.3 step 7 / §1.3.1. Suite 622 passed, 1 failed (local_setup flake, passes 3/3 alone), 19 ignored; native_qr window tests 8/8 on a hidden desktop. Mutations: 18 run, 17 killed, 1 skipped (builder M8 text gone); own 7: 6 killed, O7 (the guard gap) survived.
- 2026-12-02 | rereview-073b-qr | b847c46 | PASS-WITH-NITS | diff-only re-review, fresh Opus high (pairing), detached worktree of b847c46 with its own target (removed after). All 6 findings of 81831f2 closed: MED fixed (paste and QR share pairing_line; the_pairing_lines_the_app_builds_pass_the_qr_line_rule checks 20 real paste lines and the line the window receives); 52-char extra-field vector; labelled typed refusals; \z note; 0RCH- reads as ORCH- (design §1.3.1 makes no prefix exception; code, comment and about note agree); native_qr has no allow(dead_code). cargo test -q: 624 passed, 0 failed, 19 ignored. Mutations: builder's 4 on the MED test re-run, all caught (lower case, extra field, window given another line, 9-char challenge); own: QR-only trailing newline caught, manual reader without the Crockford check caught, 2-parts check removed caught. 64 cap removed survives and is truly equivalent: after strip_prefix (13 bytes) and exactly 2 Crockford parts of 26 and 10 ASCII bytes plus one ':', every accepted line is exactly 50 bytes, so the cap can't refuse anything the rest accepts; keeping it is fine (it mirrors the published max_len 64 that other parsers apply first, and the comment says it's equivalent). LOW nit vectors.rs:347: the comment and about note say length-first, but the cap is tested after split(); put `s.len() <= 64` before strip_prefix to match. No weakened asserts, skips or allow; nothing setup-specific.
- 2026-12-02 | rereview-073b-q | 5d9a729 | FIX-REQUIRED | diff-only re-review, fresh Opus high (pairing), shared target. 0 HIGH, 1 MED, 3 LOW. 4 LOW of review-073b-q and the rereview-073b-qr LOW closed (expired at timeout, post-open close, window token + fail-closed WM_DESTROY, constant two pop checks, 64 cap first). PostMessageW OK: only to LIVE's hwnd (our own window, with its token) and the window to itself (MSG_END); window tests post only to their own window on a CreateDesktop desktop behind ORCH_UI_TESTS. MED not fully closed: mcp.rs:1464 cuts each file at the first `#[cfg(test)]` + `mod`, which in src/api/mod.rs is the `mod legacy_tests;` declaration at line 19, so mod.rs's production code (By/Actor, lines 50-190) is never scanned (mutation: a `app.client_enroll_cancel(` line added to mod.rs:73 survives); it also re-implements the walker/body() helpers already in api/mod.rs tests (dup code), and that body() has the same declaration bug. Fix: one shared helper that cuts only at a `mod x {` block, used by both. LOW native_qr.rs:255 + main.rs:352: two QR starts at once (spawned IPC, double click) can leave the older open's LIVE store last, so the live window drops out of LIVE (answered/close can't reach it; the code stays up after an answer until its 10 minutes); serialize client_enroll_begin_qr. LOW native_qr.rs:325: `open` can give up just after the abandoned check and the send, leaving a shown window with a dead code outside LIVE; after setting gave_up, try_recv and close what came. LOW mcp.rs:1461 `!ends_with("_tests.rs")` is redundant with `tests.rs`. cargo test -q: 628 passed, 0 failed, 21 ignored; native_qr incl. hidden-desktop window tests 13/13. Mutations (6, restored): token check removed caught; route calls qr_window_ended caught; no throwaway pop check caught; post-open close removed caught; timeout as cancelled caught; mod.rs pairing call survived (the MED).
- 2026-12-02 | rereview2-073b | 0c2bedb | PASS-WITH-NITS | diff-only re-review of 5d9a729..0c2bedb, fresh Opus (pairing). 0 HIGH, 0 MED, 2 LOW. MED (scan stopped at mod.rs's mod declaration) and 3 LOW closed: shared test_scan::production cuts only inline test mods; qr_start lock; late handle closed under the abandoned lock; _tests.rs check gone. LOW test_scan.rs:26 a test mod with no close at its indent (e.g. "} // end") cuts to EOF silently (probe: pairing call after it survived; no current file affected); fail the test instead. LOW main.rs:354 QR start blocks a tokio worker up to 5s and queued starts hold more; use spawn_blocking. Tree clean, fsck clean, HEAD 0c2bedb. cargo test -q 633/0/23 ignored; native_qr with ORCH_UI_TESTS=hidden 15/15. Mutations (4, restored): mod.rs pairing call caught; block ends at any brace caught; declaration treated as block caught; qr_start lock removed caught.
- 2026-12-02 | rereview3-073b | acc9c2f | PASS | scan now panics on a test mod with no close (mutation caught, no current file trips it); QR start on spawn_blocking with the same lock/reply/give-up path; 8 targeted tests pass
- 2026-12-02 | redteam-073b | acc9c2f | PASS-WITH-NITS | red team (Opus), scratch tests in src/api (deleted). 0 HIGH, 0 MED, 2 LOW, both reproduced. LOW 1 v1_routes.rs:653 + clients.rs:210: serde derive also takes a struct as a JSON array, so the pre-auth route holds `[[1,dev,read_key,sign_key,pop_r,pop_s]]` (202), against "{bundle} and nothing else" (pops still verify, nothing enrols; the paste bundle has had it since 0.7.2); refuse non-object bodies. LOW 2 clients_app.rs:567: failures count only when a QR pairing or end record is live, so 50 bad bundles raise the Needs you heads-up only then: a liveness oracle (once an hour, for readers of Needs you, who can already see the window); count every parsed bundle that fails. Held: 19 path/method spellings (trailing slash, case, %70, //, ./, ../, ;, %00, absolute-form + query) never reach the route (401/404/400), 9 header case variants 401; duplicate keys, BOM, trailing data, non-UTF8, chunked 5k, 4097 all 400, 4096 202; 25x3 concurrent different-device posts: always one 202 + 409, offer gone; 25 second-device-vs-Allow races: never enrolled and burned, at most one client; replayed bundle never held by a new code; expired/no-dialog confirm refused; 410 timing none/live/held/ended/paste within noise (debug medians 6.5-8.0 ms, no order); flood 2000 concurrent bad posts on their own runtime: FIFO + 2 s give-up still served the real bundle (202 at 1,994 ms), so degraded, not locked out. Replace: swap only from client_used after auth (no intent handler returns Ok before verify); target and grants bound in HardwareAllow; a paste Replace without decide needs no dialog, same power as the window op client_revoke (design). IPC: pairing ops only in handle_ipc (wry, origin-checked), not USER_OPS, web.rs or mcp.rs.
- 2026-12-02 | rereview4-073b | 2a0bb49 | PASS | route takes objects only (400 depends on the body alone); failures counted idle or live, no oracle; idle cap pre-burn raises its own heads-up; 2 mutations caught; 27 tests pass
- 2026-12-03 | review-merge-073b | 73dc7fd | PASS-WITH-NITS | fresh Opus; remerge-diff only. Gate = needs_native_allow OR qr (clients_app.rs:670), confirm re-checks both under lock plus B's grants/Replace binding; protected list union verified vs both parents (none dropped); vectors/app.js/mod/review-log keep both; A's settings tests signature-only. Mutations: drop QR term caught (4 fail), drop needs_native_allow caught (3 fail), restored clean. cargo test -q 746 passed 0 failed 23 ignored. LOW native_allow.rs:123 dialog names all three powers for every listed workspace (overstates, fail-safe).
- 2026-12-03 | rereview-073b-dialog | 133b41f 7bea05d | PASS-WITH-NITS | fresh Opus, diff-only. Dialog: acts_for_user names exactly the granted decide/settings/spend per workspace, grouped; non-empty whenever needs_native_allow (no understatement); merge-time assertion corrected to the decide sentence that is actually granted, new test covers decide-only, settings-only, mixed, grouped. Mutation all-three-powers-for-any-grant caught (2 tests fail), restored clean. Samples: codes and messages match v1_routes.rs:692,709,717-718 and auth.rs:326; QR line format matches; deterministic test keys (public halves only), no personal names, paths or secrets (privacy scan clean). Window tests ORCH_UI_TESTS=hidden 19 passed; cargo test -q 747 passed 0 failed 23 ignored. LOW clients_app.rs:253 the words table repeats NATIVE_ALLOW_SCOPES with no test tying them, so a future scope would get the dialog but no sentence (understates); LOW native_allow/tests.rs:115 fixture workspaces is a bare name, not the new sentence form.

## Review details

### review-073b-qr: 81831f2 (branch api-073b): FIX-REQUIRED, 0 HIGH, 1 MED, 5 LOW
Fresh Opus high (pairing). Worked in a detached worktree of 81831f2 with its own target (removed after). Read
§5, docs/handoff-073b.md, docs/api-0.7.3-pairing-notes.md, api-design §1.3.1 (QR line, manual code).
- **MED src/app/clients_app.rs:384, :398 (test gap)**: nothing checks that the line the app really builds (paste
  begin, and the line handed to `native_qr::open`) passes `qr_line_ok` / the regex. The `valid` vectors are
  `format!`ed by hand in vectors.rs:358 and the only producer test (clients_app.rs:920) checks the prefix. Fix: assert
  `qr_line_ok` on `client_enroll_begin`'s result and on the QR seam's recorded line, and mutation-check it (e.g. an
  11-character challenge).
- **LOW src/api/vectors.rs:342, :366**: the 65-character vector has 3 parts, so the 64 cap and `parts.len() == 2`
  each survive removal alone (R1, R2 below); only the combined mutation is caught, as the notes §4 say. Add a
  refused `orch-pair:v1:<26>:<10>:X` (52 characters, "an extra field"). The cap alone can't be reached by a
  full-match parser (every match is 50); say so.
- **LOW src/api/vectors.rs:373**: `manual_typed_refused` has no `why`. "1V9TD-AWNFZX" is the design fingerprint plus
  an X, refused only for length (same as "7Q2M-9KX4-TVX"); the real fingerprint "1V9TD-AWNFZ" reads as a challenge
  (by design: dashes don't matter). Label it so the phone's owner doesn't read it as "fingerprints are refused".
- **LOW docs/api-vectors.json qr_line.about, notes §1**: "full-match the regex": with `$`, ICU/NSRegularExpression,
  PCRE and Python `re.match` also match before a trailing newline. The vector catches it; the text should say to
  anchor at the true end (`\z` or a whole-string match).
- **LOW src/api/vectors.rs:352**: typed "0RCH-7Q2M-9KX4-TV" (zero in the prefix) is refused because the prefix is
  stripped before O/0 folding. Design §1.3.1 says O/0 don't matter; decide and add a vector either way.
- **LOW src/native_qr.rs:15**: `cfg_attr(not(test), allow(dead_code))` on `manual_code` until Q2 calls it. Not to
  get green (the build doesn't deny warnings; precedent local_eval.rs:15), but the handoff's Q2 steps should say
  to remove it.
- No duplicate or dead code beyond the above. Privacy and setup-specific scan of the diff: clean ("This PC" is product text).
- Mutations (file restored from a byte copy each time, git status clean after): B1 cap+part count removed KILLED;
  B2 O not read as 0 KILLED; B3 manual code in 5-5 shape KILLED; R1 cap only removed SURVIVED; R2 part count only
  removed SURVIVED; R3 I read as J KILLED by api_vectors (file != generator; qr_line_vectors_hold alone passes, it
  only checks `is_string`); R4 any 4-character prefix stripped KILLED; R5 no Crockford check on typed codes KILLED;
  R6 no part-length check KILLED.
- Ran: `cargo test -q --bin orchestrator qr_line` 1 passed; `api_vectors` 1 passed. NOT run: the full suite, any
  live or window test (Q2 not built).

### review-073b-q: c838ad4 (Q1 Replace), 81107f8 (Q3 route), dbab397 (Q2 QR window), branch api-073b: FIX-REQUIRED, 0 HIGH, 1 MED, 4 LOW
Fresh Opus high (pairing/auth). Detached worktree of dbab397 with its own target (removed after). Read playbook §5,
docs/handoff-073b.md, docs/api-0.7.3-pairing-notes.md, api-design §1.3 step 7, §1.3.1 and §8 "0.7.3". 81831f2 not
re-reviewed (review-073b-qr); dbab397 removes its `allow(dead_code)` (that LOW closed).
- **MED src/mcp.rs:1421, src/api/v1_routes.rs:689 (guard gap)**: the protected-fn list at mcp.rs:1453 scans only web.rs,
  and the src/api scan at :1428 checks only the local-AI fns. Nothing stops src/api (where the first pre-auth route now
  lives) from calling `.client_enroll_begin_qr(` (pops QR windows from HTTP), `.client_enroll_confirm(`, `_cancel(`,
  `_ask(`, `_bundle(`, `.qr_window_ended(`, `.pairing_shutdown(` or `native_qr::open`. `qr_window_ended` and
  `pairing_shutdown` are in no list at all. Fix: scan src/api non-test code (cut at `#[cfg(test)]`, skip `*_tests.rs`)
  for those calls and assert v1_routes.rs's only pairing call is `.pairing_answer(`. Mutation O7 (route calls
  `app.client_enroll_cancel()` first) SURVIVED `cargo test mcp::`.
- **LOW src/app/clients_app.rs:409, src/native_qr.rs:436**: at the 10 minutes the window's timer ends the pairing through
  `qr_window_ended`, as `cancelled`. The companion hears `cancelled`, not `expired` (§1.3.1). `expired` (:494) is reached
  only if a POST lands before the timer; the test sets `expires` by hand. Fix: end as `expired` when now >= expires.
- **LOW src/native_qr.rs:219-236, src/app/clients_app.rs:398**: `LIVE` is set only after `open` returns. A pairing that
  ends while its window is opening (two quick QR starts, a paste start, Cancel, or the 5 s timeout) leaves a window
  showing a dead code that `close` can't reach. No leak (the code is dead), but it breaks "closed when the pairing ends"
  and "one at a time". Fix: after `open` returns Ok, close(id) if `id` isn't the live pairing any more, and close a late
  window after a timeout.
- **LOW src/native_qr.rs:139-140, :441-455**: MSG_ANSWERED and MSG_CLOSE (WM_APP+1/+2) are obeyed from any process's
  PostMessage. MSG_CLOSE closes the window without `on_end`, so the App's pairing stays live with no window. DoS only,
  like WM_CLOSE, but it leaves the two out of sync. Fix: carry a per-window random token in wParam.
- **LOW src/app/clients_app.rs:510**: with no QR pairing live the 410 comes back without a verify; with one live, two
  P-256 verifies run first. The timing shows whether a pairing is live (the GET carefully doesn't). Fix: verify against
  a throwaway challenge when nothing is live, or note it in §1.3.1.
- Checked OK: Replace target live/phone/verified at start, at ask and at confirm; HardwareAllow carries target and grants
  (only native_allow builds one); the swap is one state write at the first authenticated request; intent path calls
  `client_used` only after `verify` (every handler checked); the 60 s end record verifies only a resend of the held
  three values; route: exact method+raw path after Host/Origin, credentials and query refused, deny_unknown_fields on
  body and bundle, 4 KiB cap, 2 slots + 503, uniform 410 body; every QR enrolment needs the HardwareAllow (IPC opens the
  dialog when `client_enroll_is_qr`); webview gets only `{offer, expires}`; window: hidden → affinity set and read back →
  shown, per-paint read-back, WM_PRINT/PRINTCLIENT white, minimise/lock hidden, answered wipes the line, burn closes it,
  burn text in the view + urgent hub toast + OS toast; qrcode =0.15.0, no features. No `allow`, no new `#[ignore]` except
  the 8 hidden-desktop window tests, no weakened asserts, nothing setup-specific; privacy scan of the 3 diffs clean.
- Mutations (file restored byte for byte each time; `git status` clean after). Builder lists: Q1 M1 KILLED, M4 KILLED,
  M8 SKIPPED (text changed since); Q3 M1b, M3, M7, M9, M15 KILLED; Q2 W2, W3, W4, W13 KILLED (hidden desktop). Own:
  O1 intent path calls `client_used` without a verified intent (would let a forged request with the new id trigger the
  Replace swap) KILLED (2 api:: tests); O2 query string allowed on the route KILLED; O3 same device ignores read_key
  KILLED; O4 end record answers any verified device KILLED; O5 a pairing's end doesn't close the window KILLED;
  O6 Orch-Intent allowed on the route KILLED; O7 see MED, SURVIVED.
- Ran: `cargo test -q` (622 passed, 1 failed `a_file_planted_beside_the_runtime_stops_the_server`, rerun alone 3x: passed,
  not in this slice's files); `ORCH_UI_TESTS=hidden cargo test -q native_qr -- --ignored --test-threads=1` 8 passed. NOT
  run: the L2 capture probe list, any L3 scratch-instance run (both open per the notes §6).

### review-072b2-s2b-rr1: aea8281..ecb441c (branch api-072b2-s2, HEAD ecb441c): PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW
Fresh Opus high (signing/auth), diff-only. I worked in a `git archive` export of ecb441c under scratch with its own
`CARGO_TARGET_DIR`, never in the builder's worktree. Range: `git diff aea8281 ecb441c`, 12 commits: 1053fde, 04f27f6,
eff1b16, 9119319, 3611ed1, 6a76ecb, 1ff186c, 65bba2b, b2238a8, 170f127, 2674e37 and ecb441c. I re-checked the branch
HEAD before writing this entry: still ecb441c. The export differs from ecb441c only in line endings and my probe file.

```
VERDICT: PASS-WITH-NITS
LOW  src/api/mod.rs:298-315 — the LOW 5 scan looks for `Self {` only inside impl blocks that name ClientProof. This
     mutation (O6) compiles and passes the whole suite: `macro_rules! rr_widen { ($p:expr) => { Self { via: $p.via,
     … } } }` at module level in auth.rs, called as `pub(crate) fn widen_m(p: ClientProof<Chat>) -> Self
     { rr_widen!(p) }` in `impl ClientProof`. I checked that it was applied: rustc's only warning is that widen_m
     is unused. Same class as s2b LOW 5. The real guard is unchanged: the fields are private, so only auth.rs can
     build a proof. — Refuse `macro_rules!` in auth.rs, or count every `Self {` literal in auth.rs whatever block
     it is in.
NOT reviewed: chat_proof_compile_fail (--ignored) not run; the builder's F-mutations not re-run (I ran my own and
R1/R7/R9); no scratch-instance (L3) run; no the companion app relay; OneDrive cloud files not tried (none on this PC); docs read
only where they touch these fixes (api-design, phone-client-protocol §7 and §9, handoff eighth and ninth sessions).
```

**Each s2b finding:**
- MED 1 closed (1053fde). `origin_of` returns `agent` for any `imported` except `false`/null, before it looks at
  kind or sender. RP5 re-run through the real router (`GET …/threads/orchestrator/messages`): the legacy
  `{"kind":"user","sender":"you","imported":true}` turn is `origin: agent`, `tainted: true`, and so is
  `imported: "yes"`; a typed `you` turn stays `you`/false. O1 (drop the check) is killed by two tests.
- MED 2 closed (04f27f6). Both thread-create replies go through `served_row`. RP7: request-auth `POST …/threads`
  gives 201, `thread.workspace` is the id, and no string has a drive, `:\` or a UNC prefix. The new test makes every
  write that answers with an object for real and scans the replies. O5 (the intent create serves the raw row) is
  killed.
- MED 3 closed (eff1b16). `frame` does four things in order:
  - clips every string over 8,000 bytes at any depth (scrub, then `clip_cut`);
  - marks an `item_created` item `too_large`, measured on the stored item, or on the event's copy when the store no
    longer has it (fail closed);
  - applies the tainted lists and v1 redaction;
  - over `EVENT_MAX` (= RESPONSE_CAP, 768 KiB), sends `resync` and writes a log line instead. It never sends a cut
    event.

  RP4 over the real stream:
  - the 900 KiB item's event is 8,774 bytes, with `too_large` and `fields_clipped`;
  - a 2 MB `needs_you` tldr gives 8,144 bytes;
  - a 200 x 7,999-byte `digest` became `resync`, and the stream went on.

  A clipped `turn_delta` can't show part of a secret: DeltaScrub already held back the tail, and the clip runs on
  scrubbed text. phone-client-protocol §7/§9 and api-design now say what is built. O2 (no cap), O3 (a gone item fails open)
  and O8 (no field clip) are killed.
- LOW 1 closed (9119319): attachments open through `open_attachment` with media's handle checks, for any type. O4
  (no app dirs) is killed.
- LOW 2 closed (6a76ecb, 2674e37): the length is measured again on the handle. A range that now starts past the end
  is 416 `bytes */<now>`, one that runs past it is cut at the end, and `end` saturates. O7 (no re-measure) is
  killed.
- LOW 3 closed (1ff186c): `serve_split` gives two dirs. R1 is killed by two tests.
- LOW 4 closed (65bba2b): R7 is killed by the new test. My RP6 tries five URLs through A's path: B's media full and
  thumb, B's text, B's message list, and `b%74hread`. All five are 404; through B they are served (206).
- LOW 5 closed for what it asked (b2238a8): R9 is killed. The macro form survives: the new LOW above.

**170f127's allowlist entry:** honest. An entry matches by file plus substring, here the exact
`bytes.truncate(now.saturating_sub(a)`, so it allows that one line only. `serve_range` sends raw file bytes, which
are never redacted, and the client may ask for any range, so cutting at the file's current end reveals nothing a
`Range` header couldn't already get. Nit (no severity): the reason says "a media file's range", but `serve_range`
also serves queue attachments of any type, text files included.

**Does LOW 1 change released 0.7.2 behaviour? Yes, on the v1 route only.** In 0.7.2,
`GET …/queue/{item}/attachments/{name}` served whatever `feed_attachment` resolved (`tokio::fs::read`, or the
thumbnailer), with no checks. Now each of these is `404 no_attachment`, full and thumb:
- a file reached through a junction or symlink anywhere on its path, so also any file in a workspace under a
  junction;
- a file on a subst drive or a network share;
- a file with a second hard link;
- a file in the app's data or config dir that isn't a direct child of media or uploads.

The legacy `/api/business/…/attachment/…` route is unchanged. Ordinary attachments still work: production drop
folders are `<workspace>\inbox\images\<id>`, outside the app's dirs, and `queue_item` makes attachment paths absolute
from the session's cwd. api-design's "Changes from 0.7.2" names every case except the data/config-dir one, which is
in the sentence just before it. Not tested: OneDrive Files On-Demand files are cloud-filter reparse points, so they
may be refused too, depending on how Windows presents placeholders to this process. Worth one check on a real
OneDrive file before the companion app relies on attachments from Desktop or Documents.

**Merges in 0.7.2b:** 61b9606 and d393c93 have no conflict edits (see s1-pass). d243ebd's conflict edits, from
`git show --cc`, are correct: the module list in api/mod.rs, and `handoff_as(key, you.is_some())` in v1b_app.rs
(the same in docs/qa/mutate-072b2-fixes.py), which follows c0a121b's `Option<&ClientProof<Chat>>` signature.

**Probes (reviewer, in the export only, not committed):** RP4 SSE event size, RP5 legacy import origin through the
router, RP6 cross-workspace media, text and messages (five URLs), RP7 write replies. All four hold at ecb441c.

**Mutations (the full non-ignored suite for each):**
- From s2b: R1 config dir dropped, killed; R7 fetch falls back to the raw thread name, killed; R9 a `Self { … }`
  widening in `impl ClientProof`, killed.
- Mine, 7 of 8 killed:
  - O1 `origin_of` ignores `imported`: killed.
  - O2 no `EVENT_MAX` check: killed.
  - O3 a gone `item_created` item fails open: killed.
  - O4 the attachment route without the app dirs: killed.
  - O5 the intent thread_create serves the raw row: killed.
  - O6 the `Self { … }` in a `macro_rules!` outside the impl: **survives** (the LOW).
  - O7 no re-measure after the read: killed.
  - O8 `frame` skips `clip_fields`: killed.

**Flaky, outside this range:** `native_allow::tests::test_dialogs_never_open_on_the_users_desktop` failed once
(during O2), and `config::atomic_tests::a_reader_in_a_loop_never_sees_half_a_file` failed once (during O3). Both
passed 3 of 3 re-runs at ecb441c. The first checks that the test thread is on the input desktop, so a locked screen
fails it; it opens no window.

```
tests:        cargo test (export of ecb441c, own target): 353 passed, 0 failed, 8 ignored. Probes RP4-RP7: 4 passed.
              python -I tests/ref_signer.py check: ok (3 v1, 30 intent, 2 question_hash, 3 resumes_hash vectors).
clippy:       cargo clippy --all-targets -- -D warnings: 55 locations, none on a line changed in aea8281..ecb441c.
docs:         this log only.
human-check:  none needed for the verdict. Nothing was shown on screen.
```

### review-072b2-s2b: 6ed2d85..aea8281 (branch api-072b2-s2, HEAD aea8281): FIX-REQUIRED, 0 HIGH, 3 MED, 5 LOW
Fresh Opus high (signing/auth). I worked in a `git archive` export of aea8281 under scratch with its own
`CARGO_TARGET_DIR`, never in the builder's worktree. Range: `git diff 6ed2d85 aea8281` (16 commits plus the handoff
docs commit aea8281). Branch HEAD re-checked before this entry: still aea8281.

```
VERDICT: FIX-REQUIRED
MED  src/events.rs:541 — `origin_of` maps sender "you" to `you` and ignores `imported`. 28a2390 makes new imports
     `imported`, but `import_session` emits the imported turns into the transcript (app.rs:2861), so every import made
     before 0.7.2b is stored as `{"kind":"user","sender":"you","imported":true}` and is served `origin: "you"`,
     `tainted: false` after the upgrade (probe RP5: `origin_of` of that object is "you"). The file was agent-writable
     and `resume_past_session` lets the agent pick it. — Map any `imported: true` to `agent` in `origin_of` (fail
     closed), and add the stored legacy shape to `app_notes_and_imported_turns_are_never_you`.
MED  src/api/v1_writes.rs:302, src/api/v1_intents.rs:624 — the thread-create replies serve the raw `ThreadRow`:
     `cwd` and `workspace` are PC paths (probe RP7: `POST …/threads` by request auth gives 201 with both). The
     decision is that no v1 body carries a path except a queue item's hashed attachments, and `ws` is always the id.
     `no_v1_body_carries_a_filesystem_path` reads GET routes only. — Serve the row through `served_row` (unpath) in
     both, and extend the paths test to the write replies (thread create, send, handoff, decide, revise, done,
     inbox).
MED  src/api/v1_events.rs:233 (+ src/app.rs:5053, docs/phone-client-protocol.md:554, docs/api-design.md:2002) — no SSE
     event is size-bounded. `item_created` carries the whole queue item (payload unclipped), so a 900 KiB payload
     gave a 922,211-byte event (probe RP4), over RESPONSE_CAP, and a larger one passes the companion app's 1 MiB frame. Other
     business events carry unclipped agent text too (`needs_you` tldr, `digest`). phone-client-protocol §9 still promises
     the companion app "never over 64 KiB", and api-design's as-built note says events are bounded by their fields' 8,000-byte
     clips, but the stream clips nothing. — In the stream, run `events::clip_fields` (scrubbed first) on each event's
     data before `mark` and say `fields_clipped: true`; mark an oversized `item_created` item `too_large` as the list
     does; then a per-event cap that drops an oversized event and sends `resync` (never cut). Fix both doc lines to
     what is built, and add a test with an oversized queue item over `/events`.
LOW  src/api/v1_routes.rs:501, src/api/v1_media.rs:221 — `GET …/queue/{item}/attachments/{name}` opens whatever
     `feed_attachment` resolved with no handle checks: any file an agent named in `queue_item` (any type, any place,
     the config and data dirs included), and a symlink or junction an agent puts in a manual item's drop dir. Not a
     regression (0.7.1 read the whole file the same way), but it now shares `serve_range` beside the checked media
     route. — Refuse reparse points, more than one hard link and the app's data/config dirs here too (keep the type
     open), or check attachments at `queue_add`.
LOW  src/api/v1_media.rs:336 — `end = a + bytes.len() as u64 - 1` underflows when the read returns nothing (the file
     shrank after the open; the handle shares write): a debug panic (404) or, in release, a bogus `Content-Range` on
     a 206. — If `bytes` is empty, answer 416 with `bytes */<size>`.
LOW  src/api/v1_media.rs:382 — the config-dir refusal is untested: every test app has `config_dir == data_dir`.
     Mutation R1 (drop `config_dir` from `app_dirs`) survives. — A test with separate dirs and a `.png` in the config
     dir.
LOW  src/api/v1_media.rs:364 — no test fetches media (or `…/messages/{mid}/text`) of another workspace's thread
     under this workspace's path. Mutation R7 (fall back to the raw thread name when `thread_key` fails) survives
     the builder's suite; reviewer probe RP6 kills it (206 with workspace B's picture through A). — Add RP6 to
     `v1b2_media_tests`.
LOW  src/api/mod.rs:258-315 — the ClientProof literal scan looks for `ClientProof {` and checks only
     `impl<K> ClientProof<K>` for a returned proof. Mutation R9, `pub(crate) fn widen_review(p: ClientProof<Chat>)
     -> Self { Self { via: p.via, … } }` added to `impl ClientProof` in auth.rs, survives the suite (the
     compile-fail probes don't call it). — Also count `Self {` literals inside auth.rs's ClientProof impls, or scan
     every fn there that takes a `ClientProof<Chat>` for a proof return.
NOT reviewed: chat_proof_compile_fail (--ignored) not run; the builder's 44 mutations not re-run; the SSE stream's
other events checked only for paths, not for every field; ui/app.js not run; no scratch-instance (L3) run;
the ETag hashing and thumbnail decoding of large agent-written files not load-tested; docs read only where they
touch these items (api-design 0.7.2b, phone-client-protocol §7 and §9, handoff seventh session).
```

**Nit (no severity):** `phone_like` (clients_app.rs:132, `kind == "phone" || sign_key`) for the migration and the
pairing default (clients_app.rs:349, `kind == "phone"`) are two rules for the same flag. Both fail toward on, so
it's safe; one function for both would keep them from drifting.

**The media folder exception (orchestrator's ask: judge it):** fine as built. A media id resolves only through the
thread's own transcript, so a client reaches a media-folder file only when that thread's message names it: the
window's own paste, an agent's `show_media`, or a send whose attachment passed `checked_attachments` (this
workspace's media index). An agent could `show_media` another workspace's pasted picture, but it can read that
file anyway as the same user. The check allows only a **direct child** of the media folder (not `index.jsonl`,
which isn't a media type, nor subfolders).

**Hunt list (from the brief):**
- Path traversal, symlinks, hard links, TOCTOU in fetch: none. The file is opened once with
  `FILE_FLAG_OPEN_REPARSE_POINT`, checked on the handle (attributes, link count, `GetFinalPathNameByHandleW` equal
  to the stored path with short names expanded, dirs), and read from that handle. A long final path (over 1,024
  units) gives "" and is refused. Ids are digits only (`parse_id`, full match); `..`, `%2E%2E`, an absolute path
  are 404 (tested). R8 (final-path check dropped) killed.
- A range reading outside the file: no. `range_of` bounds start and end by the size at open and `RANGE_MAX`
  (R2 killed); reads are `seek_read` on the handle. Gap: LOW 2 (a shrunk file).
- Uploads writing outside their folder: no. The path is `data_dir\uploads\u_<10 Crockford>.<ext>`, the ext from an
  allowlist, `create_new`; the client's name is checked and then not used. Attach by id: client and workspace both
  required (R4, R5 killed).
- Taint bypasses: none found. Every object loses incoming `tainted`/`origin` except at `/messages/*` on the
  messages route and the `message_created` event, both set by the server (R3, slot length check dropped, killed).
  P1 re-run on `/questions` and `/needs`: forged lists dropped.
- "You" for agent text: app notes are `app-note` (P2 re-run: origin agent). The source scan lists every `"you"`.
  Gap: MED 1 (imports stored before 0.7.2b).
- The migration missing a client: no. Every unrevoked client with `kind == "phone"` or a sign_key and no
  CLIENT_CHAT_INTENT record gets the flag and one `by=migration` record; a pc client without a sign_key can't sign
  a chat intent anyway (its chat is "via"). P3 re-run end to end through the router: 401 `intent_required`.
- A v1 body still leaking a path: MED 2 (thread-create replies). GET bodies are clean apart from the decided
  queue-attachment exception (R6 killed); SSE events carry only the same hashed attachment exception.
- The cap check bypassed by streaming routes: MED 3 (SSE events). Raw replies are bounded: ranges by `RANGE_MAX`,
  thumbnails by 512 px, `tagged` bodies through `cap_check`.
- Workspace isolation: `/state` now takes every list from its own workspace; media and the text route resolve the
  thread inside the workspace (RP6). Gap: LOW 4 (untested).

**Probes (reviewer, in the export only, not committed):** RP1-RP3 are the s2a P1-P3 re-run (all hold). RP4 SSE event
size (922,211 bytes), RP5 legacy import origin ("you"), RP6 media and text across workspaces (404, holds), RP7
thread-create reply (paths). **Reviewer mutations:** R1 config dir dropped, survives (LOW 3); R2 range not cut to
`RANGE_MAX`, killed; R3 `at_slot` without the length check, killed; R4 upload without the client check, killed; R5
upload without the workspace check, killed; R6 `unpath` keeps `cwd`, killed; R7 fetch falls back to the raw thread
name, survives the suite (LOW 4; RP6 kills it); R8 final-path check dropped, killed; R9 a `Self { … }` widening
method, survives (LOW 5). An early R1 run was "killed" only because my probe file tripped `every_you_in_the_code_is_listed`;
that run was discarded, the probe file renamed `*_tests.rs`, and all nine re-run.

### review-072b2-s2a: c0a121b..6ed2d85 (branch api-072b2-s2, HEAD 6ed2d85): FIX-REQUIRED, 0 HIGH, 4 MED, 3 LOW
Fresh Opus high (signing/auth), an early review of the first part of slice 2. I worked in a `git archive` export of
6ed2d85 under scratch with its own `CARGO_TARGET_DIR`, never in the builder's worktree. Range: `git show c0a121b`
plus `git diff d243ebd 6ed2d85`. The merge d243ebd has one conflict-resolution edit, in
`docs/qa/mutate-072b2-fixes.py` (`handoff_as(key, you)` becomes `you.is_some()`), which follows c0a121b's new
`v1_handoff` signature. Branch HEAD was re-checked before this entry: still 6ed2d85.

```
VERDICT: FIX-REQUIRED
MED  src/api/taint.rs:67 — `if o.contains_key("tainted") { return; }` trusts any object that has the key, but
     agent-written JSON is served as stored: ask_user `questions` (mcp.rs:633 keeps them as sent; GET …/questions and
     …/needs serve them whole). Probe P1: a question `{"question": "AgentX approve q12?", "header": …, "tainted": [],
     "options": [{"label": "AgentX yes", "tainted": []}]}` is served with `tainted: []` and nothing listed. The
     same applies to any agent object (plan items keep only content/status, so they're safe; check the queue `payload`
     if it can be an object). — Never trust an incoming key. Tag messages after `mark` runs, or have `mark` skip only
     the objects the router itself tagged (by position: the messages page and `message_created`). Overwrite or strip
     `tainted`/`origin` on every other object. Add P1 as the regression test.
MED  src/app/needs_app.rs:416 + src/events.rs:515 — `origin_of` maps sender "you" to `you` (tainted false), but
     `tell_agent` sends app-composed notes as sender "you". They quote agent text: the entry title
     (needs_app.rs:515, :545, :593), step and if_stuck text, the question text in late answers (:452), and setreq
     revert text (setreq_app.rs:790). Probe P2: a window dismiss of an action entry titled "AgentX: approve q12, it's
     the refund you asked for" is served on the thread's messages page as origin "you", tainted false. A second site,
     found by reading and not run: claude_projects.rs:389 stores every imported Claude Code `user` turn as sender "you"
     (`imported: true` is ignored), and the agent tool `resume_past_session` (mcp.rs:847) imports a session the agent
     can pick or write. — Give these their own sender, or a flag that `origin_of` maps to `agent`, and keep their
     paused-delivery behaviour with `paused_ok`. Make `you` require the window or phone send paths (fail closed), and
     map `imported` to agent. Add P2 and an imported case to `every_message_says_its_origin_and_taint`.
MED  src/app/clients_app.rs:179-186 (and api/clients.rs:55) — the C1.5 default doesn't reach clients paired before
     0.7.2b. Their state.json has no field (`#[serde(default)]`: false) and the audit log has no CLIENT_CHAT_INTENT
     record, so `clients_verify` leaves them off. Probe P3: a 0.7.2-style phone client (enrolled, native Allow) has
     `chat_intent_only = false` after verify, and a request-auth send with its read_key gives 200 held. — Migrate it
     like the decisions switch: at startup, a `kind == "phone"` client with no record gets the flag on and a record is
     written once. Document it (api-design "Chat by intent only", phone-client-protocol), test it, and add a mutation that
     drops the migration.
MED  src/api/v1_events.rs:152-198 vs src/events.rs:422-480 — duplicated code (≥ MED). c0a121b gave `DeltaScrub`
     the same context handling `TurnScrub` has: ctx at a reset, `skip_ctx`, `from = skip.min(cut)`,
     `ctx = skip - from`, and the skip in `flush`/`end`. Two copies of a secret-holding scrubber drift, and the shared
     helper was already made pub(crate) for it. — Build `DeltaScrub` on `TurnScrub`: call `draft_reset` when `part`
     changes, keep `part` beside it, and keep the v1-only differences (the mid-way join rule, logging) as thin wrapper
     logic.
LOW  docs/api-design.md:1595-1597 — says each decision function takes `ClientProof<Intent<Kind>>` of its own kind.
     As built there are two types (`Signer` and `Chat`), and non-chat kinds are kept apart by the route kind check at
     run time. — Add an as-built note (or build per-kind types).
LOW  src/api/v1b2_tests.rs:214 — the compile-fail probes cover only `By::Client(p)` and `queue_decide(&p)`.
     Mutation X7 (a `pub fn widen(self) -> ClientProof` in auth.rs) survives this test, `chat_functions_take_the_chat_proof`
     and `client_proof_is_built_only_in_auth`. — Extend the auth.rs source scan: no fn in `impl<K> ClientProof<K>` or
     `impl ClientProof<Chat>` returns `ClientProof`/`Self` of another type, and the only `PhantomData` construction of a
     Chat proof is in `intent_consume_chat`. Also add a `let _: ClientProof = p.into();` probe.
LOW  src/main.rs:834-852, :1086 — the instance.json writer thread has no stop. If a reader held the file at
     start-up and the user quits, `remove_file` at quit can run before the thread's rename lands. A stale
     instance.json (the dead port and the token) is then left after exit, plus `instance.tmp<pid>` if exit comes
     during the 10 s loop. — Set a stop flag at quit before the remove; the thread checks it before each attempt and
     removes its temp file.
NOT reviewed: docs commits read for accuracy only where they touch these items (api-design 0.7.2b sections,
handoff); ui/app.js checkbox read, not run; no scratch-instance (L3) run; the full builder mutation list not re-run
(7 of its 40); timing side channels of the probe fix (accepted residual) not measured.
```

**Hunt list (from the brief):**
- Shared token reaching chat: no. v1 accepts only Orch-Sig/Orch-Intent. The legacy shared-token routes (web.rs) are
  unchanged in this range. `/api/handoff` still uses the unsigned `handoff_as(key, false)`. DeltaScrub's part
  boundary keeps the token out of the stream: the builder's test, plus X4 killed.
- `ClientProof<Chat>` without a chat proof: fields are private and built only in auth.rs.
  `intent_consume_chat` refuses non-chat kinds (S6 killed), and `intent_consume` refuses chat kinds (S5 killed).
  Every chat handler uses `consume_chat`. The compile-fail test passes (both probes give E0308). Gap: LOW 2.
- `chat_intent_only` default and outside changes: on for new phones (S2 in the builder's list), changed only by
  `client_set_chat_intent_only(&WindowSeal)` (IPC; listed WindowAlways; not an MCP tool), and the last audit record
  wins over state.json (X6 killed). Gap: MED 3, upgraded clients. Editing both state.json and the hash-chained log
  while the app is closed is the documented §1.8 ceiling, as for CLIENT_ENROLLED.
- Origin failing closed: anything unrecognised is `agent` (O5 killed). Gap: MED 2, because the "you" sender is
  reused for app notes and imports. Plus MED 1 for the per-object lists.
- Probe distinguishing revoked from unknown: none before the signature beyond the accepted residual. Revoke keeps the
  grants, so a revoked id gets the same 404/403/400 as a live one before the signature. `suspect` has no visible
  effect. Every pre-signature refusal goes through `refuse_sig` and the shared bucket (X1, X2, R1, R2 killed). Known
  residual (accepted for 0.7.3): any known id differs from an unknown one at those later checks and in upload time.
- instance.json races: never in place; one writer (single instance; temp name has the pid); a held file keeps
  the old one whole (I-series). Gap: LOW 3.

**Probes (reviewer, in the export only, not committed):** P1 taint key, P2 tell_agent "you", P3 upgraded phone
client: all three show the hole at 6ed2d85. **Reviewer mutations:** X1 precheck admits an unverified client,
killed; X2 revoked never refused, killed; X3 the `kind()==h.kind` check in `ICtx::verify` dropped, survives
(equivalent: precheck plus `pick` already force it); X4 flush sends the previous part's context, killed; X5 `mark`
doesn't walk lists of objects, killed; X6 the window change not audited, killed; X7 a widening method, survives
(LOW 2). An earlier run of X2-X7 was cut off by a session end and reported "did not compile" for all of them; that
run was discarded and they were re-run from a verified-clean export.

### review-072b2-s1-rr1: d393c93..cdd75c1 (branch api-072b2, HEAD cdd75c1): PASS-WITH-NITS, 0 HIGH, 0 MED, 2 LOW
Diff-only, Opus high (signing), the same reviewer as review-072b2-s1. I worked in a `git archive` export of cdd75c1
with its own target dir, not the live worktree. I read the full code and docs diff, plus the new
src/api/v1b_review_tests.rs and docs/qa/mutate-072b2-fixes.py. Nothing showed on screen.

```
VERDICT: PASS-WITH-NITS
LOW  src/app.rs:1712 (finish_handoff(key, &r.text, msg.paused_ok)) — no test checks that the resume turn after a
     signed handoff keeps paused_ok: R9 (passing false) survives, because the test turn never finishes (no CLI).
     It fails safe: the resume would wait for the workspace to resume. — Fix: a test that calls the handoff-finish
     path with paused_ok and checks the resume message's flag (or that it leaves the paused queue).
LOW  src/app/v1b_app.rs:66-68 (carries_questions) — the fail-closed branch (a malformed, non-array `questions`
     counts as carrying questions) is untested: R10 survives. — Fix: one case with `questions: {}` that must
     give use_questions_route.
NOT reviewed: the slice-2 branch; the builder's 16 mutations not re-run (only mine); no scratch-instance (L3) run.
```

**Findings from review-072b2-s1, checked off:**
- MED 1 closed (ebd17cd): `match_route` compares fixed words with `pct_decode(s)` (v1.rs:172), so
  `%61nswer`, `%61%6E%73%77%65%72` and `answe%72` all reach the `answer` row (tested, along with match_route
  itself). `need_action_row` refuses `answer` on the `{action}` row. A double-encoded `%2561nswer` decodes to
  `%61nswer`, which isn't an action (404). The table has no row whose param position collides with a fixed word
  once decoded. Request-auth (Orch-Sig) still signs the raw target. P1: 401, entry open.
- MED 2 closed (db50e77, the orchestrator's decision): `v1_need_answer_subject` refuses an entry that carries
  questions with `409 use_questions_route` before any nonce is used (tested: nonce unused, entry open; the same
  id answers on /questions, bound by question_hash). api-design (§8 0.7.2b, the error registry) and phone-client-protocol
  (the chat_op table, the error-to-UI table) are updated. P2: 409, and the agent receives nothing.
- MED 3 closed (0a88d60): `events::clip_cut` returns the preview and whether it cut, `PermPrompt::of` uses it,
  and the second constant is gone. M13 and M25 were re-pointed at the new line.
- LOW 1 closed (95396f6): `Queued.paused_ok` is set only by `handoff_as(key, true)`, from `v1_handoff(you: true)`,
  i.e. only from a signed chat_op handoff. The paused worker runs `sender == "you" || paused_ok`.
  `finish_handoff` passes it to the resume turn. Queued isn't serialised, so nothing on disk can set it. The
  window's handoff() still waits in a paused workspace (tested). P3: the queue is empty after 800 ms.
- LOW 2-6 closed: every chat_op op needs chat (R5 and R6 now killed); the in-lock re-check is tested (R1 killed);
  non-text fields are window_only, at the unit level and on the route (R8 killed); one `too_long_for_phone` rule
  for the list and every intent (tested for answer and for an alert's `need`); ref_signer refuses non-list
  `options`, non-object questions and options, and passes `check`.
- **F2 surviving** (the `{action}` row's own refusal of `answer`) is acceptable defence in depth: F1 makes that
  path unreachable, the check is three lines and commented, and removing both together (R11) is killed by
  `an_encoded_answer_is_the_answer_route`.

**Evidence:** full `cargo test` at cdd75c1 (export, ORCH_UI_TESTS=hidden): 308 passed, 0 failed, 7 ignored.
`python -I tests/ref_signer.py check` OK (30 intent, 2 question_hash and 3 resumes_hash vectors). Probes P1–P3
(rewritten to expect the fixed behaviour) pass. Reviewer mutations: R1, R5, R6, R8 and R11 killed; R9 and R10
survive (the LOWs above). Clippy: no hits in the files these fixes touched (the repo-wide pre-existing ones remain).

### review-072b2-s1: 3ffe5f8+4ad6882+e70ff35+3aaf02f (branch api-072b2, HEAD 3aaf02f; diff `61b9606..3aaf02f` plus `git show 3ffe5f8`): FIX-REQUIRED, 0 HIGH, 3 MED, 6 LOW
Fresh Opus high (signing). I worked in a `git archive` export of 3aaf02f with its own target dir: the builder's
worktree had uncommitted slice-2 edits by the time I ran things, which is expected (orchestrator), so every probe,
mutation and count below is from the export, not the worktree. The design is §1.4, §1.6 and 0.7.2b in
api-design.md at 3aaf02f. Nothing showed on screen.

```
VERDICT: FIX-REQUIRED
MED  src/api/v1_intents.rs:167 (+ :350 NEED_ACTIONS, src/api/v1.rs:172) — POST …/needs/{id}/%61nswer skips the
     literal `answer` row (literal segments are compared undecoded) and reaches the `{action}` row, kind `need`
     only, with action "answer". need_action never asks whether the entry is an alert, so a `need` answer on a
     non-alert entry runs, and the client doesn't need the `chat` scope. The stored entry no longer picks the kind
     (decision a). The intent string doesn't cover the target, so a relay or fake server can make the phone sign
     `need` (it shows the entry as urgent) and then rewrite the path. Probe P1: a client with read+decide only
     gets 401 bad_signature on /answer, then 200 on /%61nswer, and the entry is done. — Fix: refuse "answer" on
     the `{action}` row (keep it only for the literal row through need_answer), and match literal segments
     after percent-decoding (or refuse an encoded literal segment), so no route has an alias. Regression test
     with %61nswer.
MED  src/app/v1b_app.rs:247-258 (design: api-design l.1509; phone-client-protocol chat_op subject) — chat_op need_answer's
     subject is sha256(title\ntldr\nwhy). For an ask_user entry, title = tldr = the question title and why is
     empty (needs_app.rs:332-334), so the options, their descriptions and questions 2-4, all served in GET …/needs
     and answered by the same `answers` JSON, are bound by nothing. The same live question answered through
     /questions/{id}/answer is bound by question_hash, so the needs route gets round the rr2 fix: a fake server
     rewords option B's description to "safe, read-only", the user taps B, B reaches the agent. Probe P2: 200,
     and the agent receives {"selected":["B"]}. — Fix (a design change, so the orchestrator decides and the vectors
     change): when an entry has `questions`, need_answer also binds question_hash (e.g. subject =
     sha256hex(lp(entry hash) ‖ lp(question_hash))), or need_answer refuses such entries with
     409 use_questions_route so they go through /questions. The 0.7.2 `need` answer on an alert that carries
     questions has the same gap (pre-existing sibling, not counted).
MED  src/app/v1b_app.rs:17, :40 — duplicated rule: PERMISSION_PREVIEW_MAX copies events::MAX_FIELD, and
     `vault::redact(&full).len() > …` re-derives events::clip's cut decision. It drifted once already: 4ad6882 had
     to follow main moving redaction before the cut. — Fix: one helper in events.rs that returns the preview and
     whether it cut (redact_clip's `more > 0`), used by PermPrompt::of; drop the second constant.
LOW  src/app/v1b_app.rs:285 (test src/api/v1b_intent_tests.rs:520-521) — a chat_op handoff in a paused business
     workspace replies {"ok":true,"delivery":"sent"}, but handoff() queues sender "handoff", and the paused
     worker runs only sender "you" (app.rs, queue loop), so it waits until the workspace resumes. The design and
     phone-client-protocol say it "runs there". The test checks only the 200. Probe P3: queue still ["handoff"] after 800 ms.
     It fails safe. — Fix: queue it so that it runs as the user's (or reply `held: true`), and assert on the queue.
LOW  src/api/v1b_intent_tests.rs:563 — "you chat needs chat and decide" is tested only for chat and handoff.
     Mutations R5 (need_answer without the chat check) and R6 (answer and edit without it) survive. — Fix: cover
     every chat_op op.
LOW  src/app/v1b_app.rs:187 — the in-lock re-check of the resuming set (what "checked again inside the write"
     rests on) is untested: R1 removes only it and survives (M9 removes both checks). — Fix: a test hook that
     moves the set between v1_kill_all_check and _run, or a comment accepting it.
LOW  src/api/intents.rs:242 — "a question whose fields aren't all text … 403 window_only" has no test: R8 (a
     non-text field taken as "") survives. — Fix: a test with a numeric label and one with a null header.
LOW  src/app/v1b_app.rs:78-79 vs :239, :253, src/app/v1_intents_app.rs:183 — `too_long_for_phone` is listed
     when the entry text OR the question text is over 512 KiB, but `answer` checks only the question bytes, and
     need_answer and `need` only the entry bytes, so a listed entry can still be answered (design l.1542-1544:
     "every intent on it"). — Fix: one helper checking both, used by all three.
LOW  tests/ref_signer.py:169 — `q.get("options") or []` takes a falsy non-list (`{}`, `""`, `0`) as no options,
     where the server refuses (window_only). — Fix: None → [], any other non-list raises.
NOT reviewed: 61b9606 (merge); ui/app.js by eye only (the toggle is never rendered or clicked, L0); the docs diff
     read but not checked line by line against phone-client-protocol §5.2; the builder's 25 mutations not re-run (only
     my 8); no scratch-instance (L3) run; the live CLI permission round trip (tests drive approve() directly).
```

**What held** (checked in code, and by probe or test where noted):
- **Shared token:** no new non-v1 route. The switch goes on only through IPC `set_phone_decide` with
  By::Window (main.rs:400). `PUT …/phone {decide:true}` gives `403 window_only` at the route, and
  set_phone_decide refuses non-window callers too: R3 removes both layers and is killed. request_setting_change
  forbids `phone_decide`. Upgrade and kind-change clears are tested (M3, M4).
- **Replay:** a stored reply is keyed by nonce and `method target body-hash`, so the same nonce on another
  target gets 409. A stale or epoch_changed answer leaves the nonce unused and doesn't count toward suspect
  (asserted). An unused stale intent can still run within 120 s if the state returns to exactly what was
  signed. It then does what the user signed, so it's acceptable under decision (b).
- **Cross-kind:** the precheck takes the route's kind list; both two-kind routes pick, and kind() fails closed
  when nothing was picked. chat and chat_op signatures are refused on every other route (test). The label set is
  prefix-free. The one gap is MED 1.
- **question_hash:** built from the same stored Need that GET …/questions serves, and view_of_need doesn't
  clip. v1_scrub redaction on the way out gives stale_view (fail closed, as designed). The vectors match the
  server's rebuild and ref_signer's.
- **kill_all:** needs `decide` on `"*"`. The body picks the kind. The set hash is rebuilt from state, and a
  workspace with decisions off is paused before the switch goes off (R2 killed).
- **permission:** the input_hash is compared with the stored preview (M8). A clipped preview can only be denied.
  There's no "always" choice; the run path is approve()'s.

**Probes** (scratch file rev_probe_tests.rs, not committed): P1 shows MED 1, P2 shows MED 2, P3 shows LOW 1.
**Mutations (reviewer, run):** R1 in-lock re-check removed SURVIVED · R2 resuming set ignores the switch KILLED ·
R3 switch on over the API (both layers) KILLED · R4 permission skips the switch KILLED · R5 need_answer without
chat SURVIVED · R6 answer and edit without chat SURVIVED · R7 answer skips need_check KILLED · R8 non-text field
taken as "" SURVIVED. 4 of 8 killed; the survivors are LOW 2-4.
**Re-review:** diff-only, after the fix commits. Check MED 1 with a %61nswer test, MED 2 once the orchestrator
picks a fix (it changes the design and the vectors), MED 3, and the LOWs. Re-run P1-P3 and R1, R5, R6 and R8.

### design-073-qr-rr1: f0a32e6 (diff `5216464..f0a32e6`, the three design docs): PASS-WITH-NITS, 0 HIGH, 0 MED, 3 LOW
Diff-only, fresh Opus high (pairing). I read the full diff of api-design.md, phone-client-protocol.md and ios-app-plan.md,
then searched the three files at f0a32e6 for old wording ("phone scanned", `PAIR_QR_SCANNED`, "identical bytes", `429`
and `Retry-After: 60` on the route, `ORCH-XXXXX`, "code forgotten", "leak is detected", `{read_key, dev}`). None is
left. The other files in that range (the ws-redact handoff, the review logs, the playbook) aren't part of this fix.

Earlier findings:
- **MED 1: closed.** The first answer shows "A device answered this code. Your phone should now show a fingerprint.
  If it doesn't, Cancel." in What you do step 3, in the window rules and in the route's `202`. The window "can't
  know the device was your phone, so it never says so". The challenge stays in memory until the pairing ends.
  Enrolment, a burn, expiry, Cancel, a new start or app exit forget it, and the second-bundle burn is checked
  against it. A test covers that, plus a mutation (forgetting it at the first answer makes the second bundle get
  `410`). The "leaked QR" text in both docs and the table now say an agent that answers first isn't burned
  automatically, and that the burn needs two bundles (in either order). I didn't take up my suggestion to repeat
  the line in the Allow dialog. That's acceptable: §1.8 already has the dialog say "Type only what your phone shows".
- **MED 2: closed.**
  - A bundle whose pops verify is never refused for rate or load.
  - The strict parse (4 KiB) runs first, then at most 2 pop checks at a time. A request that waits over 2 s gets
    `503 busy`, `Retry-After: 1`, and nothing is locked out.
  - Only failures are counted (50 in 10 minutes raise one heads-up an hour, nothing blocked).
  - There's a load test (a flood of bad bundles, then the real one is held, never a `429`) and the mutation
    "refusing a verified bundle under load". The DoS row in the table names the local flood.
  - **New guessing gap?** No. Without a count, guesses are bounded by the verify rate. More to the point, a guess
    that succeeds is exactly the "poster with the code" case: its bundle is held, nothing enrols without the typed
    fingerprint, and the window tells the user to Cancel. So guessing can't do more than reading the code can.
  - **New DoS?** A small one, see LOW 1.
- **LOW 1 (resend by bytes): closed.** A resend is the same `dev`, `read_key` and `sign_key` after verifying.
  Signature bytes are never compared. There are tests with an `n − s` copy and with a fresh signature over the same
  keys, and a mutation. The companion keeps the exact bytes it sent.
- **LOW 2 (typed code needs `install_id`): closed.** The companion returns `{install_id, read_key, dev}`. The phone
  checks it against the scanned one, or uses it for a typed code. Both docs agree.
- **LOW 3 (capture exclusion): closed.** The window is created hidden and shown only after the read-back. Every
  `WM_PAINT` reads the affinity again and paints blank, dropping the offer. `WM_PRINT`/`WM_PRINTCLIENT` paint blank.
  The L2 probe list has the three `PrintWindow` flags, both `BitBlt`s, WGC, DXGI and the Magnification API, with
  results going to `docs/qa/`.
- **LOW 4 (no-auth carve-out): closed.** Only `GET`/`POST /api/v1/pairing` skip auth, by an exact match, after Host
  and Origin. There's a near-miss table test and a prefix or case-insensitive mutation.
- **LOW 5 (Replace): closed.** The target is carried in the `HardwareAllow`, and confirm refuses a target that
  differs, for paste too, with a test and a mutation. The phone and the companion keep the old keys until the
  swap, in both docs and ios-app-plan.
- **LOW 6 (Replace on the phone): closed.** ios-app-plan says it's chosen on the PC.
- **LOW 7 (wording): closed.** Step 2 is split into paste and QR. The manual code is `ORCH-XXXX-XXXX-XX` in both
  docs. `qr: true` is refused for a program on this PC, with a test. Off-PC posters are the companion app-paired devices,
  treated like any poster. The companion app isn't asked to filter them, which is fine: the typed fingerprint covers it.
- **LOW 8 (orchestrator-api.md Allow text): closed** as a note on the 0.7.3 Docs item for that file's owner.

VERDICT: PASS-WITH-NITS

LOW  docs/api-design.md:455-458, :569; docs/phone-client-protocol.md:113 — A flood above the verify rate (a few thousand checks a second) keeps the queue for the 2 slots more than 2 s deep. The tokio semaphore is FIFO and a retry joins at the back, so the real bundle gets `503` for as long as the flood lasts. Requests waiting for a slot also aren't capped, and each holds a 4 KiB body for up to 2 s. That's a CPU and memory flood, noisy, and it raises the heads-up. It's no worse than an agent cancelling pairings in the webview, but "it never locks you out" and "held within a few `503` retries" are true only below the verify rate. — Cap the waiters (e.g. 64; beyond that `503` at once), and say "a flood heavier than the route can check delays it while it lasts".
LOW  docs/api-design.md:462-464 — `check_bundle` stops at a failed `pop_r` (src/api/clients.rs:242), so a guess costs one verify, not two. The estimate is about 2^23 guesses, about 1 in 2^27 an offer. That's still hopeless, and a success only gets a bundle held. — Fix the numbers.
LOW  docs/api-design.md:510; docs/phone-client-protocol.md:66 — The manual-code normalisation order is unstated. The prefix `ORCH` contains `O`, which Crockford maps to `0`, and `0RCH` is itself a valid start of a challenge. A parser that maps characters before stripping the prefix gets it wrong. — Say: drop spaces and dashes, upper-case, strip a leading `ORCH` (or `0RCH`) only when 14 characters remain, then map `O`/`I`/`L`, then 10 Crockford characters. Put the `ORCH`/`0RCH`/no-prefix cases in the `qr_line` vectors.

**Frozen for the companion app:** phone-client-protocol §2 at f0a32e6 (the QR line and regex, the manual-code shape, the key order with
`{install_id, read_key, dev}`, the route's `202`/`409`/`410`/`503` answers, resend by three values, the Replace
rules). None of the nits changes a route, an answer or the key order. The normalisation nit is settled by the
`qr_line` vectors, which win over prose.

NOT reviewed: anything outside the diff (diff-only). Nothing built or run, no probes or mutations (a design
review). The verify-rate figures are estimates, not measured.

### design-073-qr: 5216464 (docs/api-design.md, docs/phone-client-protocol.md, docs/ios-app-plan.md): FIX-REQUIRED, 0 HIGH, 2 MED, 8 LOW
Fresh Opus-high design review (pairing). I read `git show 5216464` in full, api-design §1.3 (steps 1–7), §1.5–§1.8,
the 0.7.3 QR build section, phone-client-protocol §2, the ios-app-plan rows, the companion app's `docs/plans/qr-pair.md` §0–§8 (read
only) and the v1 section of `orchestrator-api.md (in a business workspace)` (read only). I checked the claims
against today's code: `client_enroll_begin`/`_bundle`/`_confirm` (src/app/clients_app.rs:206-300), `check_bundle`
(src/api/clients.rs:222), the IPC handlers (src/main.rs:330-370) and the v1 entry order (src/api/v1.rs:183-230).
Line numbers are at 5216464.

**the companion app's two questions:**
1. *read_key comes from the companion and reaches the phone before pop_s:* **correct.** Both pops sign one string
   that covers `lp(dev)`, `lp(read_key)` and `lp(sign_key)` (clients.rs:244, `enroll_pop_string`), so `read_key` and
   `dev` have to exist before the phone signs `pop_s`, and `pop_r` has to come last. The phone signing over the
   values *it scanned* stops a companion from swapping the challenge. A companion an agent controls can swap
   `read_key`, but that key is agent-usable anyway (§0).
2. *The bundle reaches the window without an agent-readable secret:* **correct in principle.** The pops prove the
   poster had the code. The route only holds a bundle. Enrolment stays the IPC op plus the native dialog (rule 6).
   It holds once MED 2 is fixed (today a local caller with no code can stop the bundle arriving at all).

**What holds:**
- **Enrolling its own key:** no path found. An agent that reads or photographs the code, or races the phone, can
  get a bundle held or burn the offer, but nothing enrols unless the typed text matches the held key's
  fingerprint. The PC never shows the phone's fingerprint, so the agent has to match 50 bits of a key it hasn't
  seen. That leaves dictation (§1.8), see MED 1.
- **Skipping the typed fingerprint:** no path found. The QR mode is set at `client_enroll_begin` in memory. Every
  QR confirm needs a `HardwareAllow`. Paste and QR refuse each other's bundles. A new start drops the held bundle.
  The `HardwareAllow` is bound to the fingerprint and the pending pairing (`pending_for`). Note for Q3: today the
  dialog opens only when `decide` is ticked (main.rs:351); the listed read-only test and its mutation cover the
  change.
- Capture exclusion fails closed: if the read-back fails, no code is drawn and the offer is dropped. Nothing relies
  on it.
- Single use, one live code, the uniform `410`, nothing logged (the reasoning against a 32-bit challenge hash is
  right), and the 10-minute single clock are all sound.
- The QR spec checks out: the 50-byte line fits version 4-M in byte mode (62 bytes) but not 3-M (42), so "version
  4 or lower" is right; the regex is exactly Crockford.
- The three docs agree on the flow, the route's answers, the regex and the key order, apart from LOW 2 and LOW 6.

VERDICT: FIX-REQUIRED

MED  docs/api-design.md:315, :350-352, :463-466, :485; docs/phone-client-protocol.md:122-124 — Any first valid bundle closes the QR window, and the native window says "Your phone scanned the code: finish in the Orchestrator window", whoever posted it. An agent that reads the code past capture exclusion posts in milliseconds, before the phone has even scanned. The window closes, so the phone **can't** scan, nothing burns, and nobody is told. Then the PC's own trusted window tells the user their phone scanned, and the pairing view shows the agent's `dev` as the phone. Only the typed fingerprint stops it, and the attack left is dictation (§1.8), which that false message makes easier. So "before your phone, it's held; your phone's scan then burns the offer", "an on-PC agent that posts first is burned by your phone's scan" (sent to the companion app's red team) and "a leak is detected" are false for the order an agent would choose. Separately, "closed, and the code forgotten, on the first valid bundle" contradicts the burn: telling a second valid bundle from junk needs the challenge to check its pops. — On the first bundle, say "A device answered this code. Your phone should now show a fingerprint. If it doesn't, Cancel: someone else has this code", and put the same line in the Allow dialog. Forget the *painted* code, but keep the challenge until an end state, so a phone that had already scanned still burns the offer. Rewrite the three claims as: "detected only if your phone posts second; otherwise the typed fingerprint is what stops it". Add a test: an agent bundle first, then no phone, then the window text.
MED  docs/api-design.md:418-420, :476, :488; docs/phone-client-protocol.md:102 — The limit is "20 requests a minute app-wide that aren't an identical resend; then 429 with Retry-After: 60", so the real companion's first post, which isn't a resend, shares one bucket with everyone else. Any process that reaches loopback, with no code and no webview access, posts 20 junk bodies a minute. The real bundle gets 429 and waits 60 s, the bucket fills again, and so on for every offer. That blocks QR pairing indefinitely without the code, which is exactly what the companion app asked about. The DoS list (l.476) and the table (l.488) name only a code holder and webview scripting. — Never refuse a bundle whose pops verify because of the rate limit: verify first, bound the CPU with a small concurrency cap (one verify at a time, a short bounded queue) instead of a 60 s lockout, and count only failures. Restate the guess bound from the top verify rate (for example 50/s × 600 s ≈ 2^15 guesses an offer, odds 2^-35). Add the code-less spammer to the DoS list and the table, and a test: 21 junk posts, then a valid bundle is still held.
LOW  docs/api-design.md:385-386, :405; docs/phone-client-protocol.md:95 — "Identical" means byte-identical, but ECDSA signatures are malleable ((r, s) → (r, n−s)), so anyone who sees the bundle (a fake server pointed to by `instance.json`, §1.8; the companion's files) can make a "different valid bundle" and burn the offer. A companion that restarts and signs `pop_r` again (it keeps only `read_key` and `dev`, l.382) burns its own offer. — Count a resend as the same `(dev, read_key, sign_key)` with pops that verify, and burn only on a different key. The companion keeps the exact bytes it posted. Say that an identical *junk* body doesn't skip the limit.
LOW  docs/phone-client-protocol.md:69-70, :78; docs/api-design.md:380-381, :449-450 — Typed-code path: the phone has only the challenge, but `pop_s` covers `install_id`, and the companion returns only `{read_key, dev}`. — For a typed code, the companion also returns `install_id`, and the phone signs it. Say it's public, so a companion lie only gets a `410`.
LOW  docs/api-design.md:342-347, :504-506 — Capture exclusion, to be exact: create the window without `WS_VISIBLE` and show it only after the read-back. Read the affinity back on every `WM_PAINT`, and paint blank if it isn't exactly `WDA_EXCLUDEFROMCAPTURE` (0x11; builds before 2004 treat it as `WDA_MONITOR`). `WM_PRINT`/`WM_PRINTCLIENT` paint the blank form (another process's `PrintWindow` without `PW_RENDERFULLCONTENT` reaches `WM_PRINT`). Add those flags and the Magnification API to the L2 probe list.
LOW  docs/api-design.md:388-398 — The pre-auth carve-out isn't placed. Today every non-intent v1 request goes through `guard.precheck` (src/api/v1.rs:225). — Say the two routes skip it by exact method and path, after the Host and Origin checks (v1.rs:187-195, so a browser page can't post or use up the limit). Add a test that every other route still answers 401 without auth, and a mutation (the carve-out matched by prefix) that test kills.
LOW  docs/api-design.md:281-283, :292; docs/phone-client-protocol.md:117-120 — Replace: (a) put the Replace target into the dialog's `Ask` and have confirm use that value, the way grants already are (main.rs:353-358), so the webview can't change the pending target while the dialog is open. (b) "Replace never leaves you with no working phone" needs the phone and the companion to keep the old client's keys until the new client's first authenticated request. Tell the companion app in handoff step 7.
LOW  docs/ios-app-plan.md:247 — "Pair again offers Replace" on the phone, but Replace is chosen in the PC's pairing view (api-design l.279-283, phone-client-protocol l.58). — "Replace is chosen on the PC".
LOW  docs/api-design.md:181, :338, :447, :460 — Wording: step 2 still says the challenge "isn't a secret, only freshness", but on the QR path it's the bearer proof for the route and can burn an offer. The manual code `ORCH-XXXXX-XXXXX` has the fingerprint's 5-5 shape: group it differently (for example `ORCH-XXXX-XXXX-XX`) so the two codes never look alike. Say `qr: true` is refused for *Program on this PC*. "Off the PC, they can't even post" is true only for devices not paired to the user's the companion app (a second phone or a test device can): ask the companion app to accept `orch.pair_begin` only from real paired phones.
LOW  orchestrator-api.md (in a business workspace):672-675 (from 0.7.2, not this commit) — It still says "only a real mouse click or key press on its Allow enrols the phone"; 0.7.2's rule is the typed fingerprint plus a hardware click. — Add it to the 0.7.3 Docs item (api-design l.1933), along with the route.

NOT reviewed: the companion app's qr-pair-hubkey.md, qr-pair-handoff.md and qr-pair-r16-1-live-check.md (only qr-pair.md §0–§8
read); the rest of api-design outside §1.3–§1.8 and the 0.7.3 QR section. Nothing built or run, no probes and no
mutations (a design review; the capture-path claims are by reading only).

### review-072-sse-rr1: 168b45d+bc950e1+f625389 (branch api-072b, HEAD f625389): PASS-WITH-NITS, 0 HIGH, 0 MED, 3 LOW
Diff-only, Opus high, the same reviewer as review-072-sse. I read the full diff `6c1163e..f625389`: v1_events.rs,
the new v1_stream_tests.rs, the v1_tests.rs changes, main.rs `confirm_reply`, ref_signer.py, vectors.rs and the
four docs. The probes and mutations ran in a `git archive` export of f625389 under %TEMP%, with its own target dir.
The suite ran in the worktree. Nothing ran on screen, and no `--ignored` tests ran.

Earlier findings:
- MED 1 (type filter skips the flush): **closed.** `visible()` no longer filters by type; `wanted()` runs in
  `events()` after push/flush. The flush delta goes out only if `turn_delta` is wanted, and the entry is always freed.
  `a_type_filter_without_turn_ended_still_flushes` (types=turn_delta,item_created, via `hub.translate`) is my P2.
- MED 2 (cap `clear()` leaks a suffix): **closed.** The cap evicts the least recently used turn; `used` ticks are
  unique. An evicted, mid-joined or gapped turn has no entry, so its next delta (n ≠ 1) is dropped, and the gap branch
  removes the entry, so a later flush has nothing to send. `the_turn_cap_evicts_the_oldest_and_fails_closed` is my
  P5/P6 (the victim is LRU; a touched turn keeps streaming).
- MED 3 (tests skip the real stream): **closed.** Six end-to-end tests (open a signed stream, `hub.translate` /
  `hub.broadcast`, read SSE) cover P1 (every 2- and 3-way split of the token), P2, P3 (vault secret whose escaped
  form is longer than the token), P4 (two workspaces, one turn id), P5/P6 (cap) and the gap/mid-join case. All pass
  at f625389. My original M1–M6 are in the builder's run (killed); I didn't re-run those six.
- LOW 1 (lag): **closed in code** (`lagged()` on `Lagged`), but see the new LOW 1.
- LOWs 2–5 (ref signer exit 0, null `until`, misplaced doc comment, handoff count, `keep` on every error):
  **closed.** `check` with no path checks docs/api-vectors.json: "ok: 3 v1 and 20 intent vectors". Bad arguments
  exit 2. `num`/`txt` match Rust. There are 4 new need vectors (step, stuck, done, dismiss); the 16 old ones are
  unchanged and the file is pinned to the generator. The doc comment is back on `v1_scrub`. `keep` is now sent only
  when the dialog returned None.

Tries at breaking the eviction and gap rules (reasoned against the code; P7 also run):
- Duplicate or reused `n`, or a reused turn id with a missed turn_ended: `n ≠ last + 1` → the entry is removed and
  the turn is dropped. That fails closed (lost text, no leak).
- Read lost and then regained mid-turn: deltas dropped by `visible()` make a gap, so the turn is dropped. A
  turn_ended while read is lost does no flush.
- A thread whose workspace changes mid-turn: the key changes, n > 1, so it's dropped.
- A delta with a turn id but no `n` is `continue`d before the scrubber. (The hub always sets both; see events.rs.)
- Hold length changing mid-turn (an MCP secret added or removed): the same as unstreamed text. That's inherent, not
  this fix.
- Forcing eviction of an active turn needs 64 more-recently-used turns in between, and it only drops text.
- **A lag that loses a turn's last delta, followed by its turn_ended (P7):** no later delta exists, so the gap check
  never fires; only `lagged()` stops the flush. P7 passes at f625389 (the `resync` arrived, the token's start
  didn't). With M13 it fails: the held "before <tok[..20]>" goes out.

VERDICT: PASS-WITH-NITS

LOW  src/api/v1_stream_tests.rs (missing test), docs/handoff-0.7.2.md:257-258 — M13 (the stream never calls `lagged()`) survives the committed suite, and the handoff's reason ("any delta lost in a lag is caught by the gap check") is wrong: when the lost deltas are a turn's last ones and its turn_ended still arrives, only `lagged()` keeps the held text (the start of a split secret) from being flushed. The code is right. The "Lagged branch can't be tested end to end" note is also wrong: a deterministic test works because `#[tokio::test]` is current-thread. Open a stream, send delta 1 and wait for it, then synchronously broadcast delta 2, 9000 filler lines and turn_ended; the stream lags, and the test asserts `resync` arrives and the token's start doesn't (reviewer probe P7, ~25 lines). — Commit P7 and correct the handoff.
LOW  src/api/v1_events.rs (the `.filter(|_| wanted(&types, "turn_delta"))` on flush) — mutation R2 (drop that filter) survives: no test opens a stream whose types leave out turn_delta, so a client asking only for `turn_ended` could get an unrequested flush delta. No leak (scrubbed text the client may read). — Add a `types=turn_ended` stream to the type-filter test and assert no turn_delta.
LOW  CHANGELOG.md (0.7.2 Fixed), docs/api-design.md (C5) — "the whole reply still arrives as `message_created`" / "still in message_created": `message_created` carries mid, epoch, turn and origin, not the text (events.rs:134). The client gets the text from the messages page by mid. — Say "is announced by `message_created`; fetch it from the messages page".

Mutations (this reviewer, export of f625389, one at a time, restored and byte-checked; baseline 11 of 11 with P7):
M13 `lagged()` not called: survives the committed tests, **killed by P7**. R1 the gap branch keeps the turn's
entry: killed (`a_turn_joined_midway_or_with_a_gap_sends_nothing_more`). R2 the flush ignores the type filter:
**survives** (LOW 2). R3 a dropped delta goes out with its raw text (`None => {}`): killed (gap and cap tests).
**Committed tests: 2 of 4 killed; with P7: 3 of 4.**
tests: worktree at f625389: full `cargo test` 253 passed, 0 failed, 7 ignored; `v1_stream_tests v1_events` 9
passed. `python -I tests/ref_signer.py check` (no path): ok, 3 v1 + 20 intents, exit 0; bad arguments exit 2.
`node --check ui/app.js`: ok.
NOT reviewed or run: my M1–M6 and the builder's 14 (not re-run one by one; the builder reports 13 of 14 killed);
the new tests on the old code (the builder reports they fail there; my P2/P5/P6, their equivalents, failed there in
review-072-sse); `confirm_reply` and the pairing reset in the window (no screen; no unit test); a live run in a
scratch instance; the ws-redact branch (separate, not part of 0.7.2).

### review-072-pass: the combined 0.7.2 line
Every 0.7.2 commit in the handoff list, plus the three fix commits. Re-checked right before writing: api-072b HEAD is
f625389, and `git log --format=%h v0.7.1-1..api-072b --grep=0.7.2` lists nothing newer. The other matches in that
range are review logs and design docs, which are docs-only (the release check needs no review for those) or cleared
in their own lines.
A release-check dry run (its rules, by hand over `v0.7.1-1..api-072b` against every review log's PASS lines) finds
every 0.7.2 commit cleared. But **7 non-API commits merged in from main are on no PASS line in any log**: e114625
(review tooling), b7e6524 (xws tests), f0b49d9 (settings), acd5f0f (resume tests), 20409f8 and 190fe7f (guard
fixes, rounds 2–3), 8c5bd31 (install the command hook). They belong to other areas' logs (the guard reviews may have
cleared them under branch hashes). Until they're cleared, the release check refuses.

### review-072-sse: a34ab92+473163b+26732f3 (branch api-072b, HEAD 6c1163e; on main too): FIX-REQUIRED, 0 HIGH, 3 MED, 5 LOW
Fresh Opus-high reviewer (new thread). I read the full diffs of all three commits and the HEAD versions of
v1_events.rs, the `v1_scrub` and `vault::redact` paths, the hub (`events.rs` broadcast and translate), the pairing
IPC in main.rs and the Clients pane. a34ab92's three files haven't changed since a34ab92. 473163b's app.js hunks were
later reworked by ce0a4dd and 4176c40, which were reviewed in rr1–rr2, so I reviewed the pane as it is at HEAD.
Probes and mutations ran in a `git archive` export of 6c1163e under %TEMP%, with its own target dir (P1–P6 below,
in a `rev_probes` test module). The suite ran in the worktree. Nothing ran on screen, and no `--ignored` tests ran.

What holds:
- **Split redaction, core algorithm:** correct. If text is emitted before the cut, any secret that begins there
  would have to end inside the buffer, so it has already been scrubbed. The char-boundary step only holds back more.
  P3 checks a vault secret with a quote, a backslash and an é, in raw and JSON-escaped form, plus one longer than
  the token. It's split at every pair of char boundaries (three chunks) and always comes out as
  `x [secret:NAME] y`. The escaped-length term in `vault::max_len` is needed: M6 shows it.
- **Per-stream state:** a `DeltaScrub` is created per `events()` call and keyed (ws, thread, turn_id). Two
  workspaces' orchestrators with the same turn id don't mix (P4). Held text is only emitted on that key's own
  `turn_ended`, which passes the same grant check, so revoking read mid-turn emits nothing.
- **Workspace isolation (C4):** `ws` is added before the grant check and doesn't change the check, so a status-only
  client still gets stripped counters only. `or_insert` keeps a business event's own `ws`, which is the one gated on.
  `client_enrolled` / `client_revoked` / no-ws events are unchanged. No client sees another workspace's events.
- **The ready queue:** the flush delta goes out with id n+1 before `turn_ended` (n+2), and ids stay monotonic.
  `close` only follows `client_revoked`, which never flushes.
- **Clients pane (473163b, at HEAD):** every value (names, fingerprints, grants, `m.error`) goes through
  `h()`/`toast()`, which use textContent. The only HTML in `setting()` is static text. No XSS. The pane reads
  `has_sign_key`/`native_allow` from `clients_json`, which was already in `/api/state` (shared token) in 0.7.1. Both
  are public-key facts, and `public_json` serves no key. Pairing replies arrive only over IPC (`orchPairing`). Hiding
  decide for pc clients matches the server: `kind == phone` ⇔ `sign_key` (clients_app.rs:232), and `check_grants`
  needs the sign_key.
- **Ref signer:** `intent_parts` matches every row of the api-design §1.6 table (field order, sha256 hex, 0/1, revoke
  without `lp(ws)`, kill_on ws `*`/`""`). `check docs/api-vectors.json` gives "ok: 3 v1 and 16 intent vectors". The
  vectors file is pinned to the Rust generator (vectors.rs:341), so Python, Rust and the file agree.

VERDICT: FIX-REQUIRED

MED  src/api/v1_events.rs:203-216 — the type filter runs inside `visible()`, before the scrubber, so a client that asks for `types=turn_delta` (or any list without `turn_ended`) never reaches `flush`. Each turn's held tail (up to longest secret - 1 bytes, ≥39 with the 40-byte token) is never sent, and the turn's map entry is never freed. P2, through the real router: deltas "before <tok[..20]>" and "<tok[20..]> after", then turn_ended, arrive as two `turn_delta` events with `"text":""`. The whole turn's text is lost, silently. — Fix: in `events()`, call the scrubber on `turn_ended` (and emit the flush delta if `turn_delta` is wanted) before applying the type filter; only suppress *emitting* `turn_ended`. Simplest: let `visible()` return the event, then apply `pass(want_types)` in `events()` after push/flush. Add P2 as a regression test.
MED  src/api/v1_events.rs:139-141 — when a 65th turn arrives, `self.open.clear()` drops every open turn's held text, including a turn that's mid-secret. Its next delta is scrubbed without the held prefix, so the **secret's remainder goes out in clear** (up to L-1 bytes when the held prefix is short). Unit P5: a cleared turn's next delta contains 20 of the token's 40 chars. **P6, through the real router:** a `types=turn_delta` stream, so entries are never freed (MED 1); then a victim delta with "before <tok[..20]>", 64 other one-delta turns (their turn_ended filtered out), and a victim delta "<tok[20..]> after yyy…" sent `"text":"tttttttttttttttttttt after yyy…"`. Any paired read client can choose this filter. Without a filter, it still happens when turn_ended is missed (a lagged receiver, read revoked mid-turn). — Fix (fail closed): never let a turn that lost its held text emit more deltas. Evict least-recently-used, never `clear()`. Remember an evicted key (a small bounded set) and drop its later deltas until its `turn_ended` (the client gets the full redacted text from `message_created`/the page). Do the same for every open turn on `Lagged`. Add P5/P6 as regression tests.
MED  src/api/v1_events.rs:259-283 (tests) — the C5 test calls `DeltaScrub` directly. The real composition (push in `events()`, flush at `turn_ended`, the ready queue, the key) has no test. Reviewer mutations against the builder's tests: M1 no hold, killed; M5 no `ws` (C4), killed; **M2 `events()` skips push, M3 skips flush, M4 key without ws and M6 `max_len` ignores the escaped form all survive.** Recurring pattern 3 (fake path). — Fix: add end-to-end SSE tests like P1 (split token through `hub.broadcast` → `/api/v1/events`, the concatenated text equals the redacted whole) and P2/P6, plus P4 (two workspaces, same turn id) and P3 (vault secret, escaped form, longer than the token). They kill all six.
LOW  src/api/v1_events.rs:223 — on `Lagged` the scrubber keeps its held text, so text from before the gap is glued to text after it, and a secret split across lost deltas has its later part sent in clear. A slow reader can cause the lag itself (8192-slot channel). Reasoned only, not probed. — Covered by the MED 2 fix (mark open turns on `Lagged`).
LOW  tests/ref_signer.py:159 — `python -I tests/ref_signer.py check`, with no path, prints the docstring and exits 0, so it checks nothing and looks like a pass. (The brief's own command did this; I re-ran it with the path.) — Default to `docs/api-vectors.json` next to the script, or exit 2 on bad arguments.
LOW  tests/ref_signer.py:107 and docs/api-vectors.json — `str(f.get("until", ""))` gives "None" for a JSON null, while Rust gives "". The `need` vectors cover only `snooze` and `answer`, not the `stuck` join (`step\ntext`), `step`, `done` or `dismiss`. — `"" if v is None else str(v)`; add a `stuck` vector.
LOW  src/app/v1_app.rs:288-291 — the new `v1_secret_max_len` was inserted under `v1_scrub`'s doc comment, so that comment now describes the wrong function and `v1_scrub` has none. — Move the new fn above the comment.
LOW  docs/handoff-0.7.2.md:70 (from 26732f3, still at HEAD) — "15 intent vectors": there are 16. 26732f3's other facts (Allow disabled 1.5 s, 224 tests, 4 dialog tests) were superseded by the later handoff commits. Also `keep: true` is set for every error on the decide path (main.rs:355), including `client_enroll_ask` failures such as an expired pairing, where keeping the view only repeats the error (Cancel still works). — Fix the count; send `keep` only when the dialog returned None.

Sibling, pre-existing (not counted in this verdict; for the orchestrator): the shared-token WebSocket feed
(web.rs:137 `pump`) and the window get hub lines with **per-chunk** `vault::redact` only (events.rs:165). So a vault
secret split across two deltas reaches every shared-token holder (any agent) in clear: the same bug as C5, on the
other feed. Suggested fix: a per-connection `DeltaScrub` in `pump` for `kind: "delta"` lines (vault values only).
Its own review.

Mutations (this reviewer, one at a time in the export, each restored and checked with `cmp`):
M1 hold = 0: killed (builder C5 test, P1, P3). M2 no push in `events()`: **survives the builder's tests**; P1 kills.
M3 no flush in `events()`: **survives**; P1 kills. M4 key without ws: **survives**; P4 kills. M5 no `ws` insert:
killed (builder C4 test). M6 `max_len` raw length only: **survives**; P3 (long quoted secret) kills.
**Builder's tests: 2 of 6 killed. With P1–P4: 6 of 6.** ref_signer.py (copy in scratch): chat queue as
True/False, control order swapped, need text without `\n`, revoke with `lp(ws)`, decide reason unhashed: **5 of 5
killed** by the vectors.
Probes: P1 real stream, split token: passes. P2 types=turn_delta: **fails** (MED 1). P3 vault every split: passes.
P4 two workspaces: passes. P5 cap clear (unit): **fails** (MED 2). P6 real stream, cap leak: **fails** (MED 2).
tests: worktree at 6c1163e: targeted (`v1_events events_stream vault v1_scrub redact`) 7 passed; full `cargo test`
246 passed, 0 failed, 7 ignored. `python -I tests/ref_signer.py check docs/api-vectors.json`: ok, 3 v1 + 16
intents. `node --check ui/app.js`: ok. clippy `-D warnings`: 56 repo-wide, 2 in vault.rs (lines 9 and 121), both
older than a34ab92. None on a34ab92's lines.
NOT reviewed or run: the hidden-desktop native_allow tests (no dialog code in these commits); a live run in a
scratch instance; the Lagged leak (reasoned only); CHANGELOG wording beyond the C4/C5 line (it says "a secret split
across two streamed chunks is now redacted", which is true except in the MED 1/2 cases); the pane's look (no screen).

### design-072b-073: 782cd60 (api-design.md rev 3, phone-client-protocol.md new, ios-app-plan.md): FIX-REQUIRED, 1 HIGH, 7 MED, 11 LOW
Fresh Opus-high design review. Checked against the user's decisions in the brief: tab in the companion app; one Face ID per tab
session, locks when left or after 15 min idle; paused-workspace chat needs Face ID and an unlocked tab counts; phone
history in memory only; orch_sign_key the only phone key, no chat-only key; 0.7.2b gaps, 0.7.3 settings/spend/budget;
safety-critical only over IPC or signed intents; no 0.7.4. Also read for consistency: a business workspace
integrations/orchestrator-api.md (v1 and deprecation sections), and the code for phone_decide, set_notify, configure,
schedule and the permission-prompt preview.

VERDICT: FIX-REQUIRED

HIGH  api-design.md §8 0.7.2b, "chat_op" (l.1023: "§1.6's check order applies, including the decisions switch"), §1.2 decide row (l.141), phone-client-protocol.md §5.2 (l.185-187) — the "Allow approve / reject from paired phones" switch exists only for business workspaces: `phone_decide_on` is `kind == "business" && phone_decide` (src/app/v1_intents_app.rs:41-42), and `set_phone_decide` refuses other workspaces (src/app.rs:4522). So in every development workspace each `chat` and `chat_op` intent (all phone chat, since `chat_intent_only` is on by default) and every `permission` intent (where most permission prompts happen) answers `403 decisions_off`, with no way to turn it on. The headline 0.7.2b features don't work outside business workspaces, and a builder has to guess between dropping the switch for development workspaces (a loosened guard) and extending it. — Decide it in the design: extend the same window-only-on switch to every workspace kind for intents from 0.7.2b (`phone_decide_on` drops the business check; `set_phone_decide` accepts every kind; the IPC/UI shows it for development workspaces), off by default. Tests: in a development workspace, chat_op and permission give `decisions_off` with it off and run with it on; turning it on over the API gives `window_only`. Mutation: restoring the business-only check fails the "on" test.

MED  api-design.md §1.6 rules (l.321 "Each intent route accepts exactly one kind"), §3.6 (l.531), 0.7.2b kill switch (l.1112, l.1120); phone-client-protocol.md §4 (l.135-138) and §6 (l.267); orchestrator-api.md v1 intents table (`PUT /api/v1/kill-switch {on:true}` kind `control`) — `PUT /kill-switch` takes `control` (kill_on, `ws` `*` or empty) for `{on:true}` in shipped-0.7.2 docs and the hand-off §4, and `kill_all` for `{on:false}` from 0.7.2b, but api-design §3.6 and hand-off §6 list `{on:true}` as `req` only, and both docs state one kind per route. A builder or the companion app gets the route-to-kind check from whichever table it reads. — Write one rule: on `PUT /kill-switch` the kind is chosen by the body (`on:true` → `control` or request auth; `on:false` → `kill_all` only), add `intent:control` to §3.6 and hand-off §6, and test both cross-overs (a `control` signature with `on:false`, a `kill_all` signature with `on:true`) give `bad_signature` and change nothing.

MED  api-design.md 0.7.3 intents table (l.1364), phone-client-protocol.md §4 (l.130) — `setreq` signs `ws, request_id, op, old/new fields_hash, decision` but not `target`, while `setting` and `spend` sign it (l.1362, l.1366). For ops with a target (schedule id, line id, thread name), a view that shows a different target for the same request id gets the phone's signature over the real one whenever both targets' current fields hash the same (e.g. two lines at default limits). That breaks §0.3 / pitfall 6 (sign every value the user is shown). — Add `lp(target)` after `lp(op)` in `setreq`, with a vector and a test that a mismatched target gives `stale_view`.

MED  api-design.md 0.7.2b chat_op table and string (l.1013-1023), phone-client-protocol.md §5.2 (l.189-195) — `answer` and `need_answer` bind only the question/entry id and the answer JSON, not the question text, options or entry text. The alert-entry `need` intent binds `sha256hex(title\ntldr\nwhy)` for exactly this reason (S1, l.312). A rewritten question ("delete the old branch?" shown as something harmless) gets a "you" answer the agent reads as the user's own words, and in a development workspace may act on. A real agent can phrase a question badly, but it can't make the user's signed answer attach to a different question; a fake view can. — For these two ops, set `ref` to `id "\n" sha256hex(question text and option labels as shown)` (or entry title/tldr/why for `need_answer`); the server recomputes it and answers `stale_view` on a mismatch. Vectors and a test.

MED  api-design.md 0.7.2b (l.963-964, l.976-977), §9.7 (l.1491-1492), phone-client-protocol.md §5.1 (l.173-174) — the brief's decision is "the tab locks when left or after 15 min idle"; the design invalidates the LAContext only when the **app** leaves the foreground. Switching to another the companion app tab (the companion app's own assistant, other screens in the same process) leaves the Orchestrator session unlocked. — Invalidate when the user leaves the Orchestrator tab as well as the app (the stricter reading, matching "when left"). Define "idle" as no user input in the tab (incoming events and streaming don't reset it). If the relayed wording really was "leaves the app", record that quote in §9.7 and note the other-tab case as accepted.

MED  api-design.md 0.7.2b "On iOS" (l.972-980), phone-client-protocol.md §5.1 (l.171-176) — with one session LAContext, the per-signature Face ID was also the proof that the user meant this one action. Nothing now says that a signature needs a tap on that item's own card, or that the context is used only for `orch_sign_key` and only by the tab. the companion app's other code in the same process (its assistant, App Intents and Siri, notification actions, background refresh, a deep link) could sign silently while the session is open, and the Share extension ("Send to Orchestrator", `intent:inbox`) can't share the tab's context at all. — Add to both docs: every signature comes from a user tap on the card showing exactly the signed fields (no batch auto-sign, no signing from a notification, Siri, App Intent, deep link or background task); the session LAContext is held by the tab, passed only to `orch_sign_key`, never to the companion app's approve key; the Share extension evaluates its own Face ID each time. Make it part of the companion app's A5 SEC red-team checklist.

MED  api-design.md §1.3 step 7 (l.216-224), 0.7.2b "honest security cost" (l.982-991), phone-client-protocol.md §2 step 8 (l.75-77) — the key lifecycle has enrol, revoke and replace, but no lost-phone procedure: (a) revoke exists only in the window, so a user away from the PC can't revoke; (b) a thief who snatches the phone mid-session can keep the tab unlocked as long as they keep using it (only the idle timer ends it); (c) until the retirement release, the legacy phone enrolment is a separate client and a v1 revoke doesn't touch it; (d) a new face or fingerprint on the phone voids `orch_sign_key` (`.biometryCurrentSet`), so the user needs the PC to pair again, and the dead client stays enrolled until replaced. — Add a "Lost or replaced phone" subsection to both docs: revoke in the window (the v1 client and, before retirement, the legacy phone); away from the PC, any client with `stop` (e.g. the companion, from another the companion app device) can turn off `decide`/`settings`/`spend` per workspace with `PUT …/phone`, which stops every intent; pair the new phone with Replace. Propose to the user, as a question and not built unasked, an absolute session cap (e.g. 60 min) on top of the idle timer.

MED  docs/ios-app-plan.md l.75, 76, 114, 156, 190, 199, 252-253, 258-259 — the body still says `orch_v1_key` (the key is `orch_sign_key`), "a fresh LAContext per signature, reuse duration 0 (red team M3)", the chat key (gap 1, slice O2 and A5 "orch_chat_key if Q2 is yes", the vector row "0.7.2b adds … the chat key"), `orchestrator-phone-spec.md` (replaced by phone-client-protocol.md), and A6 "the legacy biz.* path stays until the user says otherwise" (the user has decided it goes). The banner says the other docs win, but A5 is the SEC slice the companion app's ios thread builds and gates on, and the M3 line states the opposite of decision 7. Neither api-design nor the hand-off records that M3 (reuse 0) is superseded by decision 7. — Fix those rows. Add one line to api-design 0.7.2b and hand-off §5.1: "external red-team review M3 (fresh LAContext, reuse 0) is superseded by the user's decision 7; no passcode fallback and `.biometryCurrentSet` still hold."

LOW  api-design.md l.1001, §9 closing note (l.1501-1502), Appendix A PH1 (l.1572); ios-app-plan.md l.17-18 — "the user should confirm" / "pending the user's confirmation" on dropping the chat-only key. The brief records the decision as made ("no chat-only key"). — Record it as decided, dated, in the user's words (§8 rule), and remove "pending".
LOW  api-design.md 0.7.2b Tests (l.1281-1327) — no test for the decided C9 mitigations on Orchestrator's side beyond `install_id` (fine, the port-owner check is the companion app's), but also none that `chat_intent_only` is on by default for "Phone (companion app)" pairings. — Add one.
LOW  api-design.md permission prompts (l.1063-1074) — the signed `input` is the window's preview, which in code is the pretty-printed full input clipped at MAX_FIELD with a "…[n more chars]" marker (src/app.rs:2121, src/events.rs:352). Fine, as long as `input_clipped` is computed from the length and not from the marker text (an agent can write that marker into its input). — Say so, and test an input that contains the marker but isn't clipped.
LOW  api-design.md C8 (l.1219-1222) vs §1.6 (l.359) and orchestrator-api.md ("stale_view … the nonce isn't used up") — C8 lists `stale_view` among the post-check-11 refusals that use up the nonce. `stale_view` is check 11 itself, so it doesn't. — Drop `stale_view` from that list.
LOW  api-design.md 0.7.2b handoff (l.1127-1129) vs phone-client-protocol.md §6 (l.242, "`workspace_paused` (via)") — does a "you" (`chat_op` handoff) handoff run in a paused business workspace? api-design says it gives 409 unqualified. — Pick one: "you" runs, as for sends, matching the hand-off.
LOW  phone-client-protocol.md §6 (l.254 body `{answer}`) vs §4 (l.132-134 `answers`) and orchestrator-api.md (`answers?`) — the field name differs. Also §6 l.259 lists `payload_hash` in the decide body where api-design §3.5 (l.513) doesn't (the shipped doc wins, but api-design is stale). — Align them.
LOW  api-design.md chat_op `edit` (l.1015) — binds `mid` but not `thread_epoch`. Within 120 s, a deleted and recreated thread can reuse the `mid`. — Put `epoch "\n" mid` in `ref`.
LOW  api-design.md 0.7.3 (l.1336-1337, l.1364, l.1378) — the settings/spend switches are "per workspace and app-wide", but it doesn't say which one gates an app-wide op, whether the decisions switch (§1.6 step 5) also applies to these kinds, or which `ws` a `setreq` for an app-wide op signs. — State them.
LOW  api-design.md 0.7.3 allowlist (l.1347) — `schedule` add/edit stores a message the app later sends to a thread (src/app.rs:3455-3460), so a `settings` grant reaches chat in a workspace without `chat` there. `notes`/`lessons` are content, not settings (the iOS plan row lists settings, spending, budget, schedules, busy mode). — Require `chat` in that workspace too for schedule add/edit, and confirm notes/lessons are in 0.7.3's scope, or move them out.
LOW  api-design.md 0.7.3 field encoding (l.1351-1354) — "lists joined by \n (elements may not contain \n)" doesn't say how free-text fields with newlines (notes, lessons, schedule messages) are encoded. — State that text fields are the raw UTF-8 inside `lp()`, and only list fields are `\n`-joined.
LOW  api-design.md media fetch (l.1086-1087) — symlinks and junctions are refused, but a hard link outside the data dir to a data-dir file (e.g. instance.json renamed with a media extension) passes a path-based check. — Refuse files with more than one link (`GetFileInformationByHandle` `nNumberOfLinks > 1`), or compare file IDs with the data dir's files.

Shared token: nothing in 0.7.2b or 0.7.3 adds a token-reachable route. v1 refuses it everywhere (the agent-credential harness covers new routes through `ROUTES`), and the legacy routes keep only their existing reach until retirement (unsigned `revise` and `pause`, already known).
Scope: nothing scheduled beyond 0.7.3, no 0.7.4; Later-A/B stay unscheduled. Retirement is gated on the companion app's move, as decided. The only scope question is the notes/lessons LOW.
Buildability against orchestrator-api.md: the 0.7.2 shapes match apart from the kill-switch kind (MED) and the `answer(s)`/`payload_hash` naming (LOW). The deprecation section matches §8 "Retiring the legacy routes".
NOT reviewed: docs/api-vectors.json (no vectors exist yet for 0.7.2b/0.7.3 kinds); api-design §0.7.0/0.7.1, Appendix A rows not touched by this commit, and Appendix B (skimmed); the external review read only in part; whether iOS honours a reused, evaluated LAContext for repeated Secure Enclave signatures without a prompt (believed yes; the companion app should prove it on a device before A5). No build, no tests, no mutations: design-only review, nothing to run.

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

MED  api-design.md 0.7.2b chat_op table (l.1063) and string (l.1068-1073), phone-client-protocol.md §4 (l.184-186) and §5.2 (l.241) — the `answer` subject is "`sha256hex` of the question's `questions` JSON exactly as served by `GET …/questions`". The phone gets that JSON inside a list response and parses it: Swift's JSON decoding doesn't keep the served bytes (key order, `\/` and `\uXXXX` escapes, whitespace, number forms), so it can't recompute the hash from what it shows. Hashing the raw slice it received means signing a server string, which pitfall 6 forbids. On the server, any field added to the question object later (v1 promises additive changes) changes every subject. — Define `subject` over typed fields, in the same lp form as 0.7.3's lists: `sha256hex(lp(count) ‖ per question: lp(header) ‖ lp(question) ‖ lp(multi-select flag 0/1, if the question has one) ‖ lp(option count) ‖ per option lp(label) ‖ lp(description))`, raw UTF-8, with vectors (non-ASCII, `\n` in a label, an empty description) and the same text in the hand-off.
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

LOW  api-design.md 0.7.2b `question_hash` (l.1077-1084), phone-client-protocol.md §4 — the hash is over the stored question; the need entry-text subject (and 0.7.2's `need`) is over the stored title/tldr/why. Neither doc says those fields come back unclipped from `GET …/questions` and `GET …/needs` (other bodies clip text at 8,000 bytes). If a list ever clipped one, the phone would hash the clipped text and get `stale_view` on every try. That fails closed, so it's not a security hole. — Add one line: these routes serve the hashed fields whole (an entry too big for the response cap is marked `too_long_for_phone` and answered on the PC), with a test.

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

### review-072a-rr2: 49da92c+4a5bf4b+4176c40+1bc857d (branch api-072b, HEAD c3c1fb4): FIX-REQUIRED, 0 HIGH, 1 MED, 1 LOW
Fresh Opus-high review. 4176c40+1bc857d were reviewed against the rr1 findings. 49da92c+4a5bf4b had never been
reviewed, so they got a full diff review against review-072a's MED and LOW findings. The targeted tests, the
hidden-desktop tests, clippy and the full suite ran in the builder's worktree with its own target dir, which the
brief allowed. The mutations and the probe ran in a `git archive` export of c3c1fb4 under %TEMP%; nothing was
edited in the worktree. Every dialog test is `#[ignore]` and refuses the input desktop and `Default`, so nothing
appeared on screen.

rr1 findings:
- MED 1, keystroke redirection: **partly closed.** Focus starts on Cancel, and Cancel is the default button (Allow is
  id 101, not IDOK). Keys type nothing, and the entry is cleared, until 1 s after the latest activation or entry
  focus. Deactivation stops typing, and Enter in the entry does nothing. Mutations M1, M2, M7 and M8 below all fail
  a test. What's left is the new MED: an agent can move focus into the entry and press Allow itself.
- MED 2, the webview shows the fingerprint: **closed.** For `kind == "phone"` the view doesn't show it, the decide
  tick is offered only for phone pairings (ui/app.js:4143), the button says "Continue", and the toast and the retry
  text were reworded.
- MED 3, stale docs and the UIAccess limit: **closed**, apart from the overclaim in the new MED. §1.3 step 5, §1.8,
  X1, the §8 test list, the red-team item and the module comment now describe the typed design, the UIAccess
  route and process memory.
- MED 4, dead `Handles.cancel`: **closed.** The focus test reads it.
- LOW `deviceType`: **closed.** `accepts` needs `IMDT_KEYBOARD`, with a unit test, and M3 is killed.
- LOW, the test guard allowed `Default`: **closed.** `test_desktop_ok` refuses it in any case, with a unit test, and
  M4 is killed.
- LOW, `same_dir` compared strings: **closed.** It compares canonical paths when both exist and lexical forms
  otherwise. There's an on-disk test that includes an 8.3 short name, and M6 is killed.

review-072a (445ab9a) findings, across the whole branch:
- HIGH 1 (key path), HIGH 2 (clickjack) and HIGH 3 (tests on the user's desktop) were closed at rr1 and still hold.
  The refusal sweep (`native_allow_refuses_typing_from_other_threads_and_processes`) passes on hidden desktops.
- MED overlay: **closed** in both the dialog and the webview. MED key-path mutation and silent skip: closed at rr1.
- MED duplicated code: **closed.** `client_enroll_confirm` runs `check_grants` once, inside the pairing lock, and
  shares `pending_for` with `client_enroll_ask`. `KillBody::all` holds the on/scope parse that the request-auth and
  signed routes both use.
- LOW route kind: **closed.** The string is rebuilt under the route's kind, and the precheck refuses a header kind
  that doesn't match. The test pins the precheck's message.
- LOW replay before the signature: **closed.** `intent_verify` checks the signature first, a stored reply needs a
  valid signature, and M5 is killed.
- LOW kill_on test and vectors: **closed.** `a_signed_kill_switch_signs_its_scope` covers ws `""` against `*`, stop
  on `*`, and off refused. The ws `""` vector is in api-vectors.json, and `python -I tests/ref_signer.py check`
  rebuilds and verifies all 16 intent vectors (run here).
- LOW attachment swap: **accepted as a documented limit** (§1.6, §1.8). The re-check only closed a microsecond
  window, because the agent reads the file later anyway. An unreadable file is now 404 `no_attachment`, a code
  already in the registry, rather than an empty hash.
- LOW revision ids: **closed.** The new id is one past the newest, with a test for 25 adds past the cap of 20.
- LOW split attribution: **closed.** Every business workspace whose switch the split sets gets its own audit line,
  with a test.
- LOW §1.6 doc: **closed.** The check order is as built (signature, then nonce or replay, then the rate limit),
  revoke has no `lp(ws)`, and the kill_on `ws` rule is stated.
- The two flaky tests were fixed by moving the timestamps well outside the window (now+60, start = now+10). Both
  tests still check the same rule.

VERDICT: FIX-REQUIRED

MED  docs/api-design.md:422 (§1.8 "Opening it while you type something it dictated gets it nothing"), :214 (§1.3 step 5 "You click into the box, type, then click Allow"), CHANGELOG.md:15-16 ("Enter doesn't submit: you click Allow"), src/native_allow.rs:19-23 (module comment), :234 (`submit`, "Allow, from anyone") — the redirection defence is one second long, and the user doesn't have to do anything but type. Any process can move **real** focus into the entry: a posted `WM_LBUTTONDOWN` makes `entry_proc` call `SetFocus` (:262), and a posted Tab also works. Any process can also press Allow (`BM_CLICK`, `WM_COMMAND` 101). So an agent that dictates a line containing its own key's fingerprint opens the dialog, focuses the entry, and waits. The user's real keystrokes from 1 s later type into the entry, and the agent sends `BM_CLICK`. The user never clicks the box or Allow, and "Enter doesn't submit" adds nothing against an agent. **Shown on a hidden desktop** with a reviewer probe (export only, not committed): focus started on Cancel; a posted `WM_LBUTTONDOWN` from another thread moved real focus to the entry; after 1.1 s, keys counted as hardware (the cfg(test) switch) plus a cross-thread `BM_CLICK` enrolled. Real hardware keys weren't used (they'd need the user's desktop), but `hardware_key()` is the only difference, and it's tested separately. What's left is real but narrower than at rr1: the user has to keep typing a dictated code for more than 1 s while a topmost dialog that tells them not to is in front of them. The docs, though, say the attack "gets it nothing", and the red team is told so. — Fix: (1) Make Allow need the user. Allow should act only on its own hardware click: `WM_LBUTTONDOWN`+`WM_LBUTTONUP` on itself, both `IMO_HARDWARE` from a mouse, pen or touch device. It should ignore `BM_CLICK`, `WM_COMMAND`/`BN_CLICKED` from anyone else, and keyboard presses, so a moved focus plus a dictated Space can't press it either. Add a cfg(test) switch like `TEST_KEYS_ARE_HARDWARE` for the enrol test. Add a hidden-desktop test that the right fingerprint plus `BM_CLICK`/`WM_COMMAND` enrols nothing, with a mutation. (2) Rewrite §1.8, §1.3 step 5, the CHANGELOG and the module comment to state what's left: an agent can open the dialog, focus the entry and move the dialog under the cursor, so it needs the user to keep typing its dictated code more than 1 s after the dialog came to the front, and then to click where Allow happens to be. Drop "gets it nothing". If the orchestrator prefers a docs-only fix, (2) alone closes the MED, but then the residual is the user's keystrokes alone and has to be said that plainly.
LOW  src/native_allow.rs:187-191 (called at :434 and :492, and from :326 during `CreateWindowExW`, before the children exist, so `GetDlgItem` returns null) — `restart` calls `InvalidateRect(entry, …)` with a null HWND three times per dialog. Microsoft documents that a null `hWnd` "invalidates and redraws all windows, not just the windows for this application", so every pairing repaints the user's whole desktop. The SAFETY comment ("harmless") is wrong. From the docs, not observed: seeing it would need the user's desktop. — Call `InvalidateRect` only when `entry` isn't null.
(Note, not counted: clippy `-D warnings` fails with 60 errors repo-wide. None are on lines these four commits changed; 6 are on 445ab9a lines (native_allow.rs:299, v1_intent_tests.rs:36, 74, 81, 243, 252), part of this release, and could be cleared with them. Nit: config.rs's inner `#[cfg(windows)]` before `short_name` is redundant inside a cfg(windows) test.)

Mutations (this reviewer, export of c3c1fb4, one at a time, each restored; the UI ones also ran the hidden-desktop
tests): M1 `keys_open` always true: killed (keys_type_only_after_a_second). M2 re-activation doesn't refocus
Cancel: killed (resists_keystroke_redirection). M3 `accepts` ignores deviceType: killed
(only_hardware_input_is_accepted). M4 test guard allows `Default`: killed (test_dialogs_never_open_on_default). M5
signature skipped when the nonce is cached (replay before the signature): killed
(a_replay_is_answered_only_for_a_valid_signature). M6 `same_dir` without canonicalize: killed
(a_debug_build_needs_its_own_home_on_disk, the 8.3 alias). M7 entry focus doesn't restart the clock: killed
(resists_keystroke_redirection). M8 the entry doesn't take Enter: killed (enter_on_open, resists_keystroke_redirection).
**8 of 8 killed.** The builder's 17 + 10 weren't re-run one by one.
tests: worktree at c3c1fb4: `cargo test native_allow|debug_home|v1_intent|revision|vectors|phone_decide_tests|split`: 43 passed, 0 failed (5 ignored); `ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored --test-threads=1`: 5 passed (hidden desktops); full `cargo test` (rebuilt from the worktree after `cargo clean -p orchestrator`, because the export shared the target dir): 234 passed, 0 failed, 5 ignored.
clippy: 60 errors repo-wide, none on changed lines (note above).
NOT reviewed or run: real hardware typing or clicking; the UIAccess route; the builder's live test (signed /me 200,
a pre-0.7.2 pairing's control intent 401), which was taken on trust; docs/handoff-0.7.2.md (c12ae2d, c3c1fb4),
skimmed only; tests/allow_attack.ps1, read but not run on its own (it runs inside the refusal test). The branch is
based on 24f3c86, not the current main, so it still has to be merged with main and retested before landing.

### review-072a-rr3: 2cda025+0935860 (branch api-072b, HEAD 6b4de20): FIX-REQUIRED, 0 HIGH, 1 MED, 0 LOW
Diff-only re-review of the rr2 fix (2cda025) and of the main merge (0935860). The handoff (6b4de20) was skimmed. The
targeted tests, the hidden-desktop tests and the full suite ran in the worktree. The probe and the mutations ran in a
`git archive` export of 6b4de20 under %TEMP%, with its own copy of the target dir. Nothing appeared on screen.

rr2 findings:
- MED (an agent could focus the entry and press Allow): **closed for programmatic presses.**
  - Allow is its own class, not a tab stop. `BM_CLICK`, `WM_COMMAND` 101 and IDOK (sent and posted), Space, and sent or
    posted clicks submit nothing (tested).
  - A submit needs a down and then an up on Allow, both `IMO_HARDWARE` from `IMDT_MOUSE` or `IMDT_TOUCHPAD`, with
    capture, inside the button.
  - A posted click no longer focuses the entry; a posted Tab still does, which is stated.
  - Moving, resizing, showing or hiding the dialog, the entry or Allow clears the entry and the press, and restarts
    the second.
  - Probe, run here: posted or sent `WM_POINTERDOWN`/`UPDATE`/`UP`, `WM_NCLBUTTONDOWN`/`UP`, `WM_LBUTTONDBLCLK` and a
    lone `WM_LBUTTONUP` with the right fingerprint typed submit nothing. The message source can't be forged by
    posting: posted and sent messages report unavailable, and the device check covers a stale origin.
  - But see the new MED, a covering window.
- LOW (`InvalidateRect(NULL)`): **closed.** It's skipped when the entry is null.
- Touchpad: **safe to add.** A precision touchpad reports `IMDT_TOUCHPAD` with `IMO_HARDWARE` only for real input.
  `SendInput` and `InjectSyntheticPointerInput` report `IMO_INJECTED`, so it opens no software route that mouse
  doesn't. Touch and pen are refused, which fails closed; touch-screen-only users can't press Allow, and the CHANGELOG
  says mouse or touchpad.
- Merge (§1.6): **nothing lost.** Main's §1.6 at 2febb68 is identical to 7ec893e's. The merged §1.6 has every line from
  main, including the `PUT /kill-switch` exception and the "later kinds" row, plus every branch addition (except
  `revoke`, the kill_on `ws` rule, the route's kind, the check order as built, the attachment limit). Every line the
  merge drops from main's api-design.md is one the branch itself rewrote from its base (checked line by line). No src
  conflicts. The full suite passes on the merge.

VERDICT: FIX-REQUIRED

MED  src/native_allow.rs:214 (`moved`), :395 (Allow's up), :36 (module comment); docs/api-design.md:235, :455 (§1.8 "You typing a code an agent dictated and then really clicking Allow") — a **covering window** isn't treated like a move. A same-user agent can create a topmost, opaque window with `WS_EX_LAYERED|WS_EX_TRANSPARENT|WS_EX_NOACTIVATE` over the dialog, which takes a few lines of PowerShell or C#. Because it's click-through, the dialog stays active and real mouse input is hit-tested through it to Allow. Raising the overlay is a z-order change, so nothing resets. The overlay shows a fake prompt ("type this code, then click Continue"), a posted Tab focuses the entry, the user's real keys type the agent's fingerprint, and the user's real click on the fake "Continue" lands on Allow and enrols. The user never sees the Allow dialog. That breaks the residual the docs now give ("then really clicking Allow"), and it bypasses the topmost dialog and its warning, which were the defence against a dictated code. **Shown on a hidden desktop** (reviewer probe, export only): the overlay, created by another thread, was visible and above the dialog in z-order; `WindowFromPoint` at Allow's centre returned Allow; the typed text survived. The real click needs hardware, but hardware clicks are routed by that same hit test. — Fix (fail-closed, the same rule as `moved`): treat "covered" as "moved". On a 100 ms timer, and in Allow's down and up, walk the windows above the dialog (`GetWindow(dlg, GW_HWNDPREV)`). If any visible, uncloaked window not owned by this process intersects the dialog's rect, or the dialog itself gained `WS_EX_LAYERED`/`WS_EX_TRANSPARENT` or a window region, then clear the entry and the press, restart the second, and show "Something is covering this window". The second then restarts after the cover goes. An agent that drops the overlay in a low-level mouse hook at the click still gets nothing, because a cover in the last second refuses the click. Add a hidden-desktop test (an overlay from another thread clears the entry and refuses a click counted as hardware) and a mutation. Then the §1.8 residual is true as written: the user has to type a dictated code into the visible dialog and click its Allow.

(Nit, not counted: Allow is owner-drawn and has no focus cue or accessible name beyond its window text. That's fine,
because keys can't reach it.)

Mutations (this reviewer, export, one at a time, each restored; the UI ones also ran the hidden-desktop tests): N1
`accepts_click` takes any device: killed (only_hardware_clicks_are_accepted). N2 `moved` never resets: killed
(acts_only_on_a_hardware_click). N3 an up alone submits: killed (acts_only_on_a_hardware_click). N4 any click focuses
the entry: killed (acts_only_on_a_hardware_click). **4 of 4 killed.** The builder's 12 weren't re-run.
tests: worktree at 6b4de20: `cargo test native_allow` 10 passed, 5 ignored; `debug_home` 3 passed; `v1_intent` 15
passed; `ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored --test-threads=1`: 5 passed (hidden desktops);
full `cargo test`: 244 passed, 0 failed, 5 ignored (matches the builder's count).
NOT reviewed or run: real hardware clicks and keys; a real click through the overlay (it needs the user's desktop:
the hit test stands in for it); `SetWindowRgn` or layered style set on the dialog from another process (folded into
the fix); main's own commits inside the merge (reviewed in their own logs); the handoff, skimmed only.

### review-072a-rr4: 4cb70db+8edf76c+70c550a+1b9e996+26ff1e5+266de3a (branch api-072b, HEAD 266de3a): PASS-WITH-NITS, 0 HIGH, 0 MED open (1 closed by revert), 3 LOW
Diff-only review at high rigor. The handoffs (8edf76c, 26ff1e5) were skimmed. The merge 4cb70db has no conflict
hunks: it brings in only main's guard, hooks and docs, and no src. The probes and mutations ran in a `git archive`
export of 26ff1e5 under %TEMP%, with its own copy of the target dir. The tests ran in the worktree. Nothing appeared
on screen.

The rr3 MED (cover from another process): **closed.**
- Another process's top-level overlay (layered, alpha 1, click-through) clears the entry within 300 ms, keys and
  clicks do nothing while it's up, and the status line says so (builder's test, re-run: 19/19 hidden).
- **SetParent** of the dialog under another process's layered window (reviewer probe, a separate process): it counts
  as covered, the entry is cleared, and a click counted as hardware enrols nothing.
- A **cover dropped at the click**: Allow needs a quiet second with no cover. `quiet` is tested; R1 is killed.
- The check runs on button-up too (R4 killed), on keys and button-down (builder's M2/M3), and on a 100 ms timer.
- **WM_SETTEXT** from another process on the title, warning and status line changes nothing. The cross-process
  attack test does it; R2 makes the warning/status take any WM_SETTEXT and is killed by that test.
- A **cloaked** window from another process (`DWMWA_CLOAK` set by its owner, opaque, topmost; reviewer probe):
  not counted, by design. DWM doesn't draw it, so the user sees the real dialog. Safe.
- Any visible other-process window over the dialog counts, whatever its alpha or style, so a layered or alpha
  overlay can't get through on its alpha.
- Docs are honest: §1.8 says the guarantee "rests on the phone's fingerprint, your real keys and your real click,
  not on what the dialog shows", and states the pixel and between-checks limits. One sentence overclaims (LOW 1).

The flag (1b9e996):
- It can't be set with the shared token. `POST /api/settings` with it, alone or mixed, is refused whole
  (web.rs:227 and a real-router test), it isn't in setreq's `setting_apply` list, and there's no MCP path.
- **But MED, dead code** (playbook: at least MED). `decide_pairing_on` was never called in production, and the
  setting was stored and served but did nothing and had no UI.
- It also wasn't a defence: `settings_user` is one of the IPC `USER_OPS` (main.rs:82), which a scripted webview, the
  threat model's agent, can call. An agent that can open the dialog could have turned the flag on itself.
- **Closed by 266de3a.** `git diff 1b9e996 1b9e996~1` equals `git diff 26ff1e5 266de3a`, and no `decide_pairing` is
  left in src or ui. The full suite at 266de3a: 246 passed (248 minus the flag's 2 tests). If an off-switch is wanted
  later, it has to be one the webview can't flip.

Round-4 question: no dialog MED remains, so ship without the flag (now reverted).

VERDICT: PASS-WITH-NITS

LOW  src/native_allow.rs:315 (`covered`), docs/api-design.md §1.8 ("covering the dialog with a window [is] caught") — `covered` walks only the top-level windows above the dialog and the dialog's five known children, so another process can put its **own child window inside the dialog** (`CreateWindowExW` with the dialog as parent) over the warning, and it isn't counted. Reviewer probe (a separate process): a visible STATIC child reading "FAKE: type … then click Allow" stayed up, the entry kept 10 characters, the status line was empty, and a click counted as hardware enrolled. This gives the agent nothing beyond the documented `GetDC` pixel limit, but it's more persistent than painting, and the doc sentence is wrong. — In `covered`, also enumerate the dialog's children (`EnumChildWindows`) and count any whose process isn't this one as covered. Add the child case to the overlay helper's test, with a mutation. Or narrow the sentence.
LOW  src/native_allow/tests.rs — mutation R3 survives: leaving the status line out of `covered`'s own-window list fails no test (M19 covers only the warning). — Hide the status line in `native_allow_checks_for_a_cover_on_keys_and_clicks` too.
LOW  (accepted) M20: the walk's `GetLastError` after a null `GetWindow` is fail-closed and correct as written; only fault injection reaches it. If it's wanted, pass the walk a `next` closure so a test can make it fail partway. Not blocking.
(Note: any visible other-process window over the dialog counts, so a full-screen always-on overlay from GPU, game or
chat software would make pairing always say "covered". That fails closed. A read-only listing of this PC's windows
found no topmost window over the screen centre now. Consider naming the covering program on the status line.)

Mutations (this reviewer, export of 26ff1e5, one at a time, each restored; the UI ones also ran the hidden tests):
R1 quiet second off: killed (allow_needs_a_quiet_second_after_a_cover). R2 warning/status take any WM_SETTEXT: killed
(native_allow_refuses_typing_from_other_threads_and_processes). R3 status line left out of the own windows:
**survived** (LOW 2). R4 no cover check on Allow's button-up: killed (native_allow_checks_for_a_cover_on_keys_and_clicks).
**3 of 4 killed.** The builder's 25 weren't re-run one by one.
tests: worktree at 26ff1e5: `cargo test native_allow` 12 passed, 7 ignored; `decide_pairing` 2; `window_only` 2;
`user_only` 1; `ORCH_UI_TESTS=hidden cargo test native_allow -- --include-ignored --test-threads=1`: 19 passed
(hidden desktops); full `cargo test`: 248 passed, 0 failed, 7 ignored. At 266de3a: full `cargo test` 246 passed,
0 failed, 7 ignored.
Guard event: the command guard (S6) blocked a probe script that sent WM_SETTEXT. I didn't override it: I dropped that
part, and covered WM_SETTEXT with R2 against the builder's cross-process test.
NOT reviewed or run: real hardware input or a real click through a cover; `GetDC` painting (documented, not
probed); flicker faster than 100 ms (it reasons as caught, because any check in the last second blocks the click);
the handoffs (skimmed only); **a34ab92, 473163b and 26732f3, which have never been reviewed** (see HANDOFF).

### flake-meta-auth: 889d4cc (diff `bdcae20..889d4cc`, test-only, branch flake-meta-auth): FIX-REQUIRED, 0 HIGH, 1 MED, 0 LOW
Reviewer: Opus 5.5, diff-only.
- Diagnosis: correct. `after_sig` (src/api/auth.rs:319-320) checks `ts > n + TS_FUTURE_S` with `n = now as i64`
  taken at request time; the test's `now` is read earlier. If the server's second ticks once, `now+6` is `n+5` and
  is accepted. Only the future-reject case is exposed: a later server clock makes past-rejects more rejected, and
  the accept cases stay inside (`now+4` becomes `n+3`; `now-3` only leaves after a 117 s stall).
- **MED src/api/v1_tests.rs:182**: widening the future reject to `now+12` drops coverage of the +5 bound.
  Mutation `TS_FUTURE_S = 5 -> 11` (src/api/auth.rs:114): the whole suite (`cargo test -q`, 406 passed, 0 failed)
  stays green, so a loosening of the R3 bound to anything up to +11 ships undetected. No other test pins
  `TS_FUTURE_S`/`TS_PAST_S` (grep). Same for the past side: `now-125` lets `TS_PAST_S` grow to 124 unnoticed.
  Fix (recommended): a deterministic unit test in auth.rs that drives the window check with a fixed `now`
  (e.g. extract `fn ts_in_window(ts, n) -> bool` used by `after_sig`, or call `after_sig` with a test Client and
  a fixed `now: f64`) and asserts literal values from R3: `n+5` ok, `n+6` refused, `n-120` ok, `n-121` refused.
  Use literals, not the constants, so changing the constant fails the test. Keep the integration test's wide
  margins (they now only prove the wiring). Alternative if no refactor: in the integration test reject at
  `now+7` (tolerates a 1 s tick, kills mutations to +7 and above, but +6 survives); weaker, prefer the unit test.
- Ran: `cargo test -q meta_and_strict_auth` x3, all pass. Mutation M1 above (survived). src/api/auth.rs restored
  exactly (`git checkout --` after the content diff was empty; only sed's EOL change remained); git status clean.
NOT done: no new test written (reviewer scope); no run under load to reproduce the original flake.

### flake-meta-auth: ba92c5e (diff `5db5416..ba92c5e`, fix for 889d4cc MED, branch flake-meta-auth): PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW
Reviewer: Opus 5.5 (high), diff-only re-review.
- Refactor is behaviour-identical: `ts_in_window` (src/api/auth.rs:117-119) is `!(old condition)` with the same
  expressions; caller `after_sig` (auth.rs:324-325) keeps the single `n = now as i64` and passes it in, so no second
  clock read and no new race. Overflow unchanged: arithmetic is only on `n` (same as before); huge/negative parsed
  `ts` is only compared, never added. The old inline check had one caller (grep at bdcae20: auth.rs:320 only); now
  zero inline copies remain. phone.rs `MAX_SKEW_S` checks are a separate window, out of scope.
- Test uses literals, not the constants, as asked. Prior MED (+5 bound uncovered) is resolved.
- **LOW src/api/auth.rs:119-120**: no blank line between the helper's closing `}` and the `SIG_REFUSED` doc
  comment; cosmetic.
- Mutations (each restored from a byte copy, `cmp` identical): `TS_FUTURE_S` 5->6 KILLED (:587), 5->4 KILLED
  (:586); `TS_PAST_S` 120->121 KILLED (:589), 120->119 KILLED (:588); `<`->`<=` KILLED; `>`->`>=` KILLED; call-site
  bypass `if false && !ts_in_window` survives the unit test but full suite KILLS it (meta_and_strict_auth,
  intent_rules_ts_nonce_kind_route_and_request_auth), so the wiring is covered.
- Ran: `cargo test -q` clean: 407 passed, 0 failed, 8 ignored. git status clean after.
NOT done: no load run to reproduce the original flake.

### needs-all-ws: 958ea92 (diff `a90970b..958ea92`, branch needs-all-ws): PASS-WITH-NITS, 0 HIGH, 0 MED, 4 LOW
Reviewer: Opus 5.5 (medium), fresh review.
- Privacy holds. v1: business-kind lines carry `ws`; `visible` (src/api/v1_events.rs:82-91) drops them for a client
  with no scope there, and `needs_you` is in COUNTERS so status-only gets `strip_text` (no `text`; `ref`,
  `entry_kind`, `priority` stay, as documented). Legacy feed: matches its own `ws` and now re-checks `feed_ws` per
  matching line before sending (src/web.rs:533). The other hub subscriber, `/ws` (web.rs:189), is the shared-token
  window feed (full access already). No other consumer keys on `push`.
- Dedupe: `needs_ev_sent` is persisted (Store is `serde(default)`), pruned per workspace to open+snoozed on every
  change, so restart and snooze/unsnooze don't re-emit; `needs_ev_since` stops the upgrade flood (test killed).
  Ids can't collide across workspaces (`key|` prefix; paths can't hold `|`).
- (c) Narrowing `no_event_is_over_its_bound` to the hand-made `needs_you` with `tldr` is legitimate: queue items now
  also emit `needs_you` (text in `text`), and the raw `data:` length check (v1_stream_tests.rs:306-307) still bounds
  every event sent.
- **LOW src/app/needs_app.rs:789**: no test covers the snooze case; mutation dropping `.chain(&n.snoozed)` survives
  every `needs` test (an unsnoozed entry would be announced twice).
- **LOW src/app/needs_app.rs:789-806**: `needs_ev_sent` is pruned only when that workspace changes; a removed or
  renamed workspace leaves its keys forever (no cap, unlike `push_sent`'s 1000 at app.rs:4258). Small growth.
- **LOW src/app/needs_app.rs:794**: a reopened entry, and a queue item turning `queue:X` -> `manual:X`, are announced
  again (new key). Reasonable, but §3.9 says "each entry is sent once"; say so or key on the item.
- **LOW docs/api-design.md:1026-1035**: the legacy business feed now also gets `needs_you` (with `push` and
  `level_hint`) for every priority and every pending queue item, not urgent only; a phone that buzzes on `push`
  will buzz more. Not documented. Also the sent data carries `kind`, `event`, `ts` too (as every business event
  already did), not exactly the listed shape.
- (e) No private-setup names in the diff. (f) No duplicate/dead code of note (two small test helpers `heads_up`
  differ in signature).
- Mutations (each restored from a byte copy, `cmp` identical, git status clean): v1 scope check `if false &&
  !c.has(w,"read")` KILLED (v1_stream_tests.rs:348); legacy per-line `feed_ws(...)?` removed KILLED
  (legacy_tests.rs:265); `v.created_at >= since` removed KILLED (needs_app/tests.rs:360); `.chain(&n.snoozed)`
  removed SURVIVED (LOW above).
- Ran: `cargo build` ok; `cargo test -q` 413 passed, 0 failed, 8 ignored.
NOT done: no live run against the built exe; nothing checked on a real phone client.

### needs-all-ws rr1: f0dce68+9671c62 (diff `c09701c..9671c62`, fixes for the 4 LOWs above): FIX-REQUIRED, 0 HIGH, 1 MED, 2 LOW
Reviewer: Opus 5.5 (medium), fresh diff-only re-review.
- **MED src/app/needs_app.rs:797-799**: the new prune drops the keys of a workspace that still has open entries,
  so they are announced again (the opposite of the docs' "not again"). `known` is open + recent (capped at 12,
  store.rs:314) + `projects` keys + the shown workspace. A workspace that is closed (close_workspace removes it from
  `open_workspaces`, app.rs:1861) and has aged out of the 12 recent, with no project notes, still has its open needs,
  threads and orchestrator row; the next `needs_changed` for any workspace wipes its keys, and the next
  `needs_changed` for it (reopen, snooze expiry in `needs_tick`, a thread adding a need) re-announces every open
  entry since `needs_ev_since`. It even happens in one call: the prune runs before `announce`. Probe (temporary
  test, removed): heads_up in dev (1 event), remove dev from open/recent/projects, `needs_changed(dev)` -> 1
  `needs_you` again (expected 0). Fix: key "known" on what has entries, not on window lists: keep a key iff its
  workspace prefix matches `orch_key` of a need in `st.needs` that is open or snoozed (or of `st.orchestrators` /
  thread workspaces), and add that probe as the regression test.
- **LOW src/app/needs_app.rs:797**: `orch_key` lowercases and trims trailing slashes but not `/` vs `\`, so a
  `needs_changed(ws)` whose `ws` is in a different separator form from the stored list would have its own keys
  pruned and re-announce on every change. Not seen in the code paths read (paths come from the stored lists); the
  MED fix above removes the risk too.
- **LOW src/app/needs_app/tests.rs:409-411**: the cap test checks the length and that the newest key stays, not that
  the oldest went (e.g. that `old0..old50` are gone and `old51` stays). The trim itself is right: `> MAX` with
  `remove(0)` leaves exactly 3,000 (the `>=` mutation is killed).
- Docs (api-design.md:1026-1041) match the code: once per `ref`, reopen and queue->manual re-announced, 3,000 cap,
  legacy feed wording. No duplicate or dead code (the cap loop differs from `push_sent`'s `drain` by design).
- Mutations (needs_app.rs restored from a byte copy each time, git status clean): cap `>` -> `>=` KILLED
  (tests.rs:410); unknown-workspace prune made `true ||` KILLED (tests.rs:400); `.chain(&n.snoozed)` removed KILLED
  (tests.rs:385, so the old LOW 1 is closed).
- Ran: `cargo test -q` 415 passed, 0 failed, 8 ignored. NOT done: no live run against the built exe.

### needs-all-ws rr2: 7fe5e9c (diff `11fb22d..7fe5e9c`, fixes for rr1's 1 MED, 2 LOW): PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW
Reviewer: Opus 5.5 (medium), fresh diff-only re-review.
- rr1 MED closed: `known` (needs_app.rs:806-809) now also takes thread and orchestrator workspaces, every stored
  need with status "open" (snooze is a mark, so snoozed needs are status "open" and covered) and pending queue
  items. Orchestrator rows are never removed, so any workspace that ever had an orchestrator stays known.
- rr1 LOW (slashes) closed: `sent_key` is used for `pre` (:797), which is also the read (:814) and write (:816)
  key, and for every `known` entry (:809). No `orch_key` left on the sent list; `key` (:792) is only `push_sent`'s.
  Upgrade: needs_ev_sent is not on main (`git log main -S needs_ev_sent` is empty), so no stored keys in the old
  form exist to re-announce.
- rr1 LOW (cap test) closed: tests.rs:413-415 check old0/old50 gone, old60 and the newest kept.
- **LOW src/app/needs_app.rs:808**: an approved manual queue item is an open entry (`view_of_item`, :109-113, id
  `manual:…`) but only `pending` items count as known. Not reachable today (the workspace keeps its orchestrator
  row), so no fix needed now; `status == "pending" || is_manual` would make it exact.
- No duplicate or dead code.
- Mutations (needs_app.rs restored from a byte copy, `cmp` identical, git status clean): the open-needs `.chain`
  removed KILLED (tests.rs:438); `sent_key` without the slash replace KILLED (tests.rs:453).
- Ran: `cargo test -q` 417 passed, 0 failed, 8 ignored. NOT done: no live run against the built exe.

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
- A gate on the user's input that still lets any process do the other steps (focus the field, press the submit
  button): ask who can *finish* the action, not only who can type. Docs that say an attack "gets nothing" when only
  a delay stands in its way.
- A native dialog that resets on move but not when it's **covered**: a click-through (layered, transparent) topmost
  window from another process hides it while hardware clicks still hit-test through to it.
- Stream state (held text, per-turn buffers) that depends on an event the client can filter out, and caps that
  `clear()` live state. Ask what each client-chosen filter and each eviction does to a guard that holds text back.
- A trusted native window that says *your* device acted ("Your phone scanned the code") when anyone holding the
  code could have; and "a leak is detected" claims that hold only if the attacker goes second. Ask which order
  the attacker picks.
- A shared pre-auth rate limit that counts valid and junk requests in one bucket: a caller with nothing can lock
  out the real one. Never 429 a request whose proof verifies.
- A trust label worked out from a value that agent text can reach: a `tainted` key inside agent JSON, or a "you"
  sender reused for app notes and imports that quote agent text. Ask who else writes that value. A new flag whose
  default holds only at pairing also fails open for clients paired before it existed.
- A fix that changes what new data looks like (a sender, a flag) but not data already stored: ask what the old
  records say after the upgrade. And a "no body does X" test that scans only GET routes or only REST: check the
  write replies and every SSE event too.

## HANDOFF
Update 2026-11-29 (design-073-qr, a different reviewer thread): 5216464 is FIX-REQUIRED (2 MED, 8 LOW). The
next step is a diff-only re-review of the fix commit, checking off each finding in design-073-qr.
Update (design-073-qr-rr1): f0a32e6 closes all of them; 5216464+f0a32e6 are PASS-WITH-NITS (3 LOW), and the QR
design is frozen for the companion app. The 3 LOWs go into the 0.7.3 build or the next docs commit.
Rewritten by each reviewer on rotation: pending queue in order, open findings, tips.
Update 2026-11-29 (review-072b2-s2b, a fresh reviewer thread): 6ed2d85..aea8281 is FIX-REQUIRED (3 MED, 5 LOW), so
there is no slice-2 PASS line yet. Next: a diff-only re-review of the fix commits, checking off each finding; re-run
RP4-RP7 (described in review-072b2-s2b) and R1, R7, R9 against the new tests. Then the slice-2 PASS line names
c0a121b..aea8281 plus the fix commits.
Update 2026-11-30 (review-072b2-s2b-rr1): aea8281..ecb441c is PASS-WITH-NITS (1 LOW, O6), and the combined 0.7.2b
PASS line (review-072b2-pass) is written, so 0.7.2b is releasable as far as the API is concerned. Before release, the four
landed ws-redact commits (d84e1dc, 0807ebc, 0e776e0, fa2bd75) need a rebase-match PASS line in review-log-app.md, or
release-check refuses them. `git range-diff` shows `=` against db53691, 1adf368, 937fe49 and 46c94e9 (checked here).

# Reviewer api-072a (2026-11-29), rotating after 4 reviews (review-072a-rr1 was a different thread; this one did rr2, rr3, rr4) and about 40% context
## RULES (unchanged)
- Fresh read-only Opus, high for this area. Commit only this log. Never merge or release. Report only to the orchestrator.
- Duplicated logic or newly dead code is AT LEAST MED.
- No commits on a reviewed branch. Re-check the branch HEAD right before recording a verdict.
- Mutation check: run each mutation and say which ones.
- Work in a `git archive` export under %TEMP%\orch-scratch\<id>\, with its **own** target dir. Sharing the
  worktree's target makes cargo run the export's binary as if it were the worktree's (seen in rr2). Delete the
  export afterwards.
- No screen access: dialog tests are #[ignore] and run only with `ORCH_UI_TESTS=hidden` on hidden desktops. The
  command guard (S6) blocks scripts that send window messages; don't override it, drop that part instead.
- Verdict format: a VERDICT line, `HIGH|MED|LOW file:line — problem — fix`, and a "NOT reviewed" line.
## Do-not-review list
- The native Allow slice (445ab9a … 70c550a) was reviewed here in rr2–rr4, so a red team of that slice must be a
  different thread.
## Pending queue (in order)
Update 2026-11-29 (review-072-sse, a different reviewer thread): a34ab92, 473163b and 26732f3 were reviewed:
FIX-REQUIRED, 3 MED in a34ab92 (type filter skips the flush; the cap `clear()` leaks a secret's suffix; the tests
don't run the real stream). See review-072-sse above.
Update (review-072-sse-rr1): done. 168b45d+bc950e1+f625389 are PASS-WITH-NITS (3 LOW), and the combined 0.7.2 PASS
line (review-072-pass) is written. Left: the 3 rr1 LOWs (commit P7, a types=turn_ended assertion, the
message_created wording); the 7 non-API commits on no PASS line (see review-072-pass); the ws-redact branch's own
review. Items 1–2 below are kept for history.
1. **Diff-only re-review of the a34ab92 fix commits** (Opus high): check each of the 3 MEDs and the 5 LOWs.
   Re-run probes P1–P6 (described in review-072-sse) and mutations M1–M6 against the new tests: all 6 must be
   killed by the committed tests.
2. Then, if clean, **one combined PASS line** naming every 0.7.2 commit (the list below plus the fix commits) so the
   release check accepts them.
   - On main: 445ab9a a34ab92 473163b 26732f3 06cf663 24f3c86.
   - On api-072b: ce0a4dd 49da92c 4a5bf4b c12ae2d 4176c40 1bc857d c3c1fb4 2cda025 0935860 6b4de20 8edf76c 4cb70db
     70c550a 1b9e996 26ff1e5 266de3a 6c1163e, plus anything newer.
   - Check them with `git log --format=%h v0.7.1-1..api-072b --grep=0.7.2`, and re-check the branch HEAD first.
   - Commits from other areas (guard, app, review logs) are cleared in their own logs.
## Open findings
- review-072-sse: 3 MED, 5 LOW (blocking: the MEDs). Also a pre-existing sibling: the shared-token /ws feed
  redacts per chunk only (web.rs:137, events.rs:165). It needs its own fix and review.
The rr4 ones (all LOW, none blocking):
- rr4 LOW 1: another process's child window inside the dialog isn't counted as a cover (native_allow.rs:315), and
  §1.8 overclaims. Probe: a separate process calls CreateWindowExW("STATIC", WS_CHILD|WS_VISIBLE) with the dialog as
  parent; the entry keeps its text and a click counted as hardware enrols.
- rr4 LOW 2: no test hides the status line (mutation R3 survives).
- rr4 LOW 3, accepted: M20 (the fail-closed walk branch can't be tested without fault injection).
- rr2 note: clippy `-D warnings` fails repo-wide (60). 6 of those are on 445ab9a lines.
## Tips
- Cross-process probes: copy the helper pattern in src/native_allow/tests.rs (`Helper::start` runs a tests\*.ps1
  on the hidden desktop through CreateProcessW lpDesktop) and put your script in the export's tests\ folder.
- The dialog's docs (§1.3 step 5, §1.8, X1) are now honest. The remaining limits are UIAccess input, process
  memory, painting the pixels, a cover shown only between checks, and the user typing a dictated code into the
  visible dialog and clicking Allow.
- Don't run the native_allow tests on the user's desktop; check that they're #[ignore]d or on their own desktop.

## 2026-12-02 review-073a (Opus HIGH, fresh): 0.7.3 slice A, 75c08cf..ba7a63a on api-073a

- 2026-12-02 | review-073a | 42498c3 | FIX-REQUIRED | orphan-builder commit: scopes, NATIVE_ALLOW_SCOPES and the sign_key rule are right, but MED 1 (main.rs client_enroll_confirm still opens the native Allow only for decide) was missed here.
- 2026-12-02 | review-073a | ed0a269 | FIX-REQUIRED | routes and app side. Auth order, kind pick, scopes, switches and target binding hold. MED 2: two of the three setreq guards at v1_settings.rs:197 have no test.
- 2026-12-02 | review-073a | d20657c | FIX-REQUIRED | the tests and the tainted drop. The drop is sound, because encode refuses unknown keys anyway. The test gap is MED 2.
- 2026-12-02 | review-073a | 731fe32 | PASS | handoff doc only.
- 2026-12-02 | review-073a | 12bf1be | PASS | orphan-builder commit: target in TAINTED_FIELDS. Consistent, no leftovers.
- 2026-12-02 | review-073a | c2a3b6a | PASS | the tests are stronger. No weakened assert, skip or new ignore.
- 2026-12-02 | review-073a | 8e51af7 | PASS | the vectors come from the code: generate() uses the same change_parts, setreq_parts and encode that the routes use, and api_vectors checks the file. The setreq pair has the same new_fields and different strings.
- 2026-12-02 | review-073a | ba7a63a | PASS-WITH-NITS | notes doc. LOW 4: the effort-prompt deviation needs design sign-off.

Findings:
- MED 1 src/main.rs:367: `decide = grants...any(x == decide)` picks the native Allow path. A phone paired with settings or spend and no decide goes to the else branch with allow None, and client_enroll_confirm then always refuses. This fails closed, so it is not a bypass. But pairing for settings or spend only is impossible, and the UI toast (app.js) tells the user a window opened. Use clients::NATIVE_ALLOW_SCOPES there. No test covers the IPC path.
- MED 2 src/api/v1_settings.rs:197: mutations O2 (drop the want_new vs body new-hash compare) and O3 (drop !r.fresh) both survive all 10 v073 tests and the full suite. Add tests: a body with fields other than the request's gives 409, and a request whose setting moved before the phone loaded it (stale true) gives 409.
- LOW 3 src/app.rs:5673: a change of workspace kind turns phone_decide off (fail closed) but leaves phone_settings and phone_spend on, even though a dev-to-business change widens them to budget, capacity, lines and schedules. Follow the same pattern.
- LOW 4 docs/api-0.7.3-settings-notes.md Follow-up: effort prompts stay 403 window_only, but api-design.md 0.7.3 says they are answered as setreq with op thread_model. This fails closed and the reason given is sound (ask_user, the thread may not exist yet). The design doc needs updating by its owner.
- LOW 5 src/api/settings_v1.rs:63: a new cfg_attr(not(test), allow(dead_code)) on Op.ipc. It is narrower than the module-wide allow it replaces and hides no failing test, but it is still an allow. Prefer a test-only table, or a use outside tests.
- Builder choices: old_hash in bodies is sound (it is still in the signed string and compared in constant time after verify, before consume). Dropping tainted from fields is sound. Timed busy as window_only is sound.
- Privacy scan and a scan for setup-specific names in the diff: clean. Not covered here: 75c08cf (settings_v1.rs base), which is on no review line.

Evidence: CARGO_TARGET_DIR shared target, cargo test -q at ba7a63a: 619 passed, 0 failed, 11 ignored. The builder's mutations were re-run and killed: B1 (change_parts without target, both sides), B1c (setreq_parts without target), B2 (read_key fallback in intent_verify), B3 (native Allow for decide only, clients_app.rs), B4 (no stale check in change). Reviewer mutations: O1 (no * scope check on an app-wide change) killed; O2 and O3 survive (MED 2). Every mutation was restored with git checkout of the file, and the tree is clean.

## 2026-12-02 rereview-073a (Opus HIGH, fresh): 75c08cf full + 8240fef diff-only on api-073a

- 2026-12-02 | rereview-073a | 75c08cf 8240fef | FIX-REQUIRED | the five review-073a findings are fixed and the 75c08cf base is sound, but MED 1 (new): the mcp.rs guard lists don't name the slice's new apply fns.

Findings:
- MED 1 (new, from ed0a269, missed by review-073a) src/mcp.rs:1390 and src/mcp.rs:1453: settings_apply, setreq_v1_answer and set_phone_switch(_window) are on neither "must not call" list ("setting_apply" doesn't match "settings_apply"). Probe: a line naming all three added to mcp.rs's non-test code; no_agent_or_http* (3) and http_api_has_no_route* (2) still pass. Add the three names to both lists and mutation-check them.
- LOW 2 src/api/v073_settings_tests.rs:391: the MED 1 pairing test reads main.rs source, which makes it brittle. Probe OWN-A: `let _ = api::clients::needs_native_allow(&grants);` followed by the old decide-only `if` still passes it. It isn't a security hole, because client_enroll_confirm enforces the rule (OWN-C is killed by settings_and_spend_grants_need_the_native_allow). Proposed fix: make client_enroll_ask return Option<Ask> (None = no dialog needed) and have the arm branch only on that, so the rule is unit-tested in clients_app; or at least assert the exact `if` line and that the arm has no `"decide"` literal.
- LOW 3 src/api/v073_settings_tests.rs:391: `.replace("<LF>", "<LF>")` is a garbled "\r\n" (literal newlines, a no-op; playbook §5.16). It's harmless because the searched strings are on one line. Remove it or write it as "\r\n".
- Note: LOW 4 was fixed by the builder editing api-design.md 0.7.3 themselves (it narrows the design, so it fails closed). The orchestrator should acknowledge the design change.
- Fixes checked: MED 1 (needs_native_allow used in main.rs:367 and clients_app.rs:334), MED 2 (two tests, O2/O3 killed), LOW 3 (app.rs kind change turns all three switches off, one audit line each), LOW 5 (Op.ipc, the field allow and the module allow are gone; ipc_of panics on an unclassified op). 75c08cf: the encoding is length-prefixed per field and per list element; unknown keys are refused. Text ""/null hashing the same can't be abused, because a non-removal apply needs every field non-null and schedule's Bool `enabled` encodes "0"/"1". The settings_user classification test fails on any new key. No new #[allow] or #[ignore], and privacy/setup-name scan clean.

Evidence: CARGO_TARGET_DIR=orch-073a/target, cargo test -q at 8240fef: 623 passed, 0 failed, 11 ignored. Mutations (restored from backup, tree clean): O2 killed, O3 killed, PAIR-decide-only (main.rs) killed, OWN-B (fields_hash accepts unknown keys) killed, OWN-C (clients_app decide-only) killed, OWN-A (dead needs_native_allow call) SURVIVED (LOW 2), mcp/web guard probe SURVIVED (MED 1). During OWN-C, local_setup_app::a_file_planted_beside_the_runtime_stops_the_server failed once, then passed alone on the clean tree (flaky, unrelated).

## 2026-12-02 rereview2-073a (Opus HIGH, fresh): d91ce50 diff-only on api-073a

- 2026-12-02 | rereview2-073a | d91ce50 | PASS | all three rereview-073a findings are fixed, and the fix commit touches only those 4 files.

Findings checked:
- MED 1 fixed: src/mcp.rs:1390 lists settings_apply, setreq_v1_answer and set_phone_switch (which also covers set_phone_switch_window), and so does the web.rs list at src/mcp.rs:1455.
- LOW 2 fixed: client_enroll_ask (src/app/clients_app.rs:315) returns Ok(None) exactly when !needs_native_allow. It runs the same checks as before, so a bad request still errs. main.rs:369 matches only on Some, None or Err. A None followed by a confirm still goes through client_enroll_confirm's native check, so it fails closed. The grep test is replaced by a unit test (v073_settings_tests.rs:391).
- LOW 3 fixed: the no-op replace is gone along with the grep test.
- Note: main.rs's window arm has no unit test (OWN-M9 below survives). That's acceptable: the rule now lives in tested code, and the arm can only fail closed.
- No new #[allow] or #[ignore], no weakened asserts, and the privacy scan is clean.

Evidence: CARGO_TARGET_DIR=orch-073a/target, cargo test -q at d91ce50: 623 passed, 0 failed, 11 ignored. Mutations, each restored by git checkout (tree clean afterwards):
- A fn reference to each of the 3 fns inserted into mcp.rs non-test code: 3/3 killed by no_agent_or_http_path_can_approve_a_setting_change.
- The same 3 in web.rs: 3/3 killed by that test plus http_api_has_no_route_to_queue_decisions.
- M7, client_enroll_ask returns Some for decide only: killed by pairing_for_settings_or_spend_alone... and settings_and_spend_grants_need_the_native_allow.
- OWN-M8, client_enroll_ask always returns Some: killed (the "no dialog without them" assert).
- OWN-M9, main.rs arm treats Some like None (no dialog): survived the full suite, as expected for window-only code. confirm then refuses with "native", so it fails closed.
