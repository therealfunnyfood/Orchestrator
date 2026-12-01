# Handoff: API 0.7.2b slice 2 fixes (2026-11-30, builder 072b2, ninth session)

State: review-072b2-s2b **all fixed, ready for the diff-only re-review**. Branch
`api-072b2-s2`, base aea8281, code HEAD 2674e37 (this file is the commit after it). Never
amend or rebase. Worktree `..\orch-072b2`, `CARGO_TARGET_DIR=<worktree>\target`. Scratch
`%TEMP%\orch-scratch\072b2\` (`mut\` equals 170f127's `src` and `docs`; 2674e37 only
changes a test's type annotation). Tests green after the last edit: yes.

## For the re-review: every fix commit since aea8281 (oldest first)
1053fde (MED 1), 04f27f6 (MED 2), eff1b16 (MED 3), 9119319 (LOW 1), 3611ed1 (docs), then
this session: 6a76ecb (LOW 2), 1ff186c (LOW 3), 65bba2b (LOW 4), b2238a8 (LOW 5),
170f127 (LOW 2 allowlist), 2674e37 (LOW 2 clippy), and this file. The review re-runs
RP4-RP7 and R1, R7, R9.

## Done this session (L1, real router over real TCP; no scratch-instance run)
| Commit | Finding | Tests | Mutations |
|---|---|---|---|
| 6a76ecb, 170f127, 2674e37 | LOW 2: `serve_range` measures the length again on the handle after the read; a range now starting past the end is 416 `bytes */<size now>`, one running past it is cut there; `end` saturates; one `unsatisfiable` helper. 170f127 allowlists the byte cut in the cut scan (6a76ecb failed `every_cut_in_src_is_redact_clip_or_allowlisted` until then); 2674e37 is a clippy fix in the test | `a_range_of_a_file_that_shrank_after_the_open_is_416_or_cut` (unit, on `open_checked` + `serve_range`) | F5a (old code), F5b, F5c |
| 1ff186c | LOW 3: test only | `media_in_the_config_dir_is_refused_when_it_is_its_own_folder` (`serve_split`) | F6 = R1: killed by it, and on its own by `queue_attachments_get_the_media_handle_checks` (in-config.txt) |
| 65bba2b | LOW 4: test only (RP6) | `another_workspaces_thread_media_and_text_are_404_through_this_workspace` | F7a = R7 (media), F7b = R7 (text route) |
| b2238a8 | LOW 5: the scan refuses `Self { … }` inside any impl naming ClientProof, and any alias (`type X = …ClientProof…`, `ClientProof as X`) | `client_proof_literals_are_only_the_known_sites` | F8a = R9, F8b-F8e (other spellings); all 5 compile and pass the old scan |

Not killable by a test: the `bytes.truncate(...)` in LOW 2 only matters if the file shrinks
between the read and the re-measure (a race); outside that race the read is already short.

## Evidence block at 2674e37
```
tests:        ORCH_UI_TESTS=hidden cargo test -j4 -- --test-threads=4 at 2674e37: 353 passed,
              0 failed, 8 ignored. Mutations F5a-F5c, F6, F7a, F7b, F8a-F8e at 170f127:
              11 of 11 killed (docs/qa/mutate-072b2-slice2.py). Earlier mutations not re-run.
clippy:       cargo clippy --all-targets -- -D warnings at 2674e37: 50 error lines, all
              pre-existing (none on a touched line).
docs:         this file only (LOW 2-5 change no documented behaviour; 416 with the size was
              already the documented range error).
human-check:  L1 for all four. No scratch-instance (L3) run; chat_proof_compile_fail
              (--ignored) not run.
```

---

# Handoff: API 0.7.2b slice 2 fixes (2026-11-29, builder 072b2, eighth session)

State: **FIX-REQUIRED -> fixing** review-072b2-s2b (b6ac2a6 on main, in
`docs/review-log-api.md`). Branch `api-072b2-s2`, base aea8281, code HEAD 9119319 (this
file is the commit after it). Never amend or rebase. Worktree `..\orch-072b2`,
`CARGO_TARGET_DIR=<worktree>\target`. Scratch as below (`mut\` now equals 9119319's `src`
and `docs`). Tests green after the last edit: yes. Rigor: Opus high (signing/auth); each
finding in its own commit, a regression test that fails on the old code, real mutations.

## Done this session (L1, real router over real TCP; no scratch-instance run)
| Commit | Finding | Tests | Mutations |
|---|---|---|---|
| 1053fde | MED 1: `origin_of` serves anything `imported` (any value but false/null) as agent | legacy shapes + `imported: false` twin in `every_message_says_its_origin_and_taint`; legacy object in `app_notes_and_imported_turns_are_never_you` | F1, F1b |
| 04f27f6 | MED 2: both thread-create replies through `served_row` | `no_write_or_intent_reply_carries_a_filesystem_path` (thread create, send by request auth; thread create, chat, handoff, decide, revise, done, inbox by intent) | F2a, F2b |
| eff1b16 | MED 3: `v1_events::frame` (item_created `too_large`, field clips + `fields_clipped`, `EVENT_MAX` = RESPONSE_CAP -> `resync` + log); phone-client-protocol §7 row and §9 "Relay cost", api-design as built | `no_event_is_over_its_bound`; the limits test checks `EVENT_MAX` | F3a–F3e |
| 9119319 | LOW 1: attachments open through `v1_media::open_attachment` (media's handle checks, any type); `served_dirs` shared; test server `v1_tests::serve_split` | `queue_attachments_get_the_media_handle_checks` | F4a–F4e |

Mutations: `python -I docs/qa/mutate-072b2-slice2.py "$(cygpath -w "$M")" F1 ...` with
`M=$TEMP/orch-scratch/072b2/mut` (copy `src` and `docs` in first): 14 of 14 killed. F4d
(reparse attribute) is killed only by the symlink case, which runs where the account can
make symlinks (it could here); without that right F4d survives (a junction is a directory
and fails to open anyway).

**Brief's question, LOW 1 vs released 0.7.2:** yes, two v1 cases that 0.7.2 served are now
404: an attachment in a workspace under a junction, a subst drive or a network share (the
final path differs), and a hard-linked file. A file in the app's data/config dirs other
than media/uploads is also refused (agents don't normally attach from there). The legacy
`/api/business/…/attachment/…` route is unchanged and still serves them.

## Next, in order (each its own commit, test failing on the old code, mutation run)
1. **LOW 2** (`src/api/v1_media.rs` `serve_range`, `let end = a + bytes.len() as u64 - 1`):
   after the read, re-check the length on the handle (`c.file.metadata()`); if the read
   is empty or `a` is now past the end, answer 416 with `Content-Range: bytes */<size now>`
   (same shape as the `range_of` error just above); compute `end` with `saturating_sub`.
   Test: open a `Checked` with `open_checked` on a file in a `Files` dir, truncate the file
   through another handle (std opens share write), call `serve_range` with
   `Some("bytes=10-20")` and expect 416 (on the old code: a debug panic). Mutation: drop
   the re-check.
2. **LOW 3** (kills R1): with `serve_split`, a `.png` in `config_dir` shown through `show`
   gives `404 no_media` on the media route; twin: a `.png` in a `Files` dir is 206. R1 =
   drop `config_dir` from `served_dirs`' first list (it now lives there, not in `fetch`).
   The LOW 1 test's `in-config.txt` case probably already kills R1: run it and say so.
3. **LOW 4** (kills R7; model is the reviewer's RP6): a client with read on A and B; B's
   thread `worker` has media and a long message. `GET /workspaces/{A}/threads/worker/media/<mid>`
   and `…/messages/<mid>/text` must be 404 (`no_thread`), and the same through B's path
   200/206. R7 = in `v1_media::fetch`, fall back to the raw name when `thread_key` fails
   (`thread_key(c, &w).unwrap_or_else(|_| c.p("t").to_string())`); do the same mutation
   on the text route.
4. **LOW 5** (kills R9): extend `client_proof_literals_are_only_the_known_sites`
   (v1b2_tests.rs) to count `Self {` literals inside every `impl … ClientProof…` block in
   `src/api/auth.rs` (and keep `src/api/mod.rs`), or flag any fn there that takes a
   `ClientProof<Chat>` and returns `Self`/`ClientProof`. R9 = add
   `pub(crate) fn widen_review(p: ClientProof<Chat>) -> Self { Self { via: p.via, … } }`
   to `impl ClientProof` in auth.rs: the suite must fail.
5. Then the full suite, clippy, this file's evidence block, and send the re-review: diff
   aea8281..<last>, re-run RP4–RP7 and R1, R7, R9.

## 0.7.3 items added (the orchestrator, 2026-11-29, as relayed)
- **Legacy business feed: same size bound as v1.** `web.rs` `feed_events`
  (`/api/business/{ws}/events`, token auth) sends whole hub lines, so an `item_created` with
  a huge payload is unbounded there too. Left unchanged on this branch by decision. The
  legacy business routes retire once the companion app has switched over to v1.

## Evidence block at 9119319
```
tests:        ORCH_UI_TESTS=hidden cargo test -j4 -- --test-threads=4 at 9119319: 350 passed,
              0 failed, 8 ignored. Mutations F1, F1b, F2a, F2b, F3a-F3e, F4a-F4e: 14 of 14
              killed (F4d after the symlink case was added). Earlier mutations not re-run.
clippy:       cargo clippy --all-targets -- -D warnings at 9119319: 50 error lines, all
              pre-existing (none on a touched line).
docs:         api-design (Origin and taint, No filesystem paths, limits and event size as
              built, Media as built), phone-client-protocol §7 and §9, this file.
human-check:  L1 for all four. No scratch-instance (L3) run; no the companion app relay tried.
```

## Gotchas found this session
- The test apps' shared token is `"t".repeat(40)`: filler text made of `t` is redacted to
  `[redacted]` runs (an 8,000-byte field stayed 8,000 bytes). Use another letter.
- A test app keeps its workspaces inside its data dir, so a manual task's drop folder is in
  the data dir and refused by the media dir rule: use `v1_tests::serve_split`.
- `mutate-072b2-slice2.py` stops at the first named test that fails, so a mutation counted
  killed may not have been run against the later tests in its list.

---

# Handoff: API 0.7.2b slice 2 (2026-11-29, builder 072b2, seventh session)

State: slice 2 **COMPLETE**, ready for review. Branch `api-072b2-s2`, code HEAD 52abfb6 (this
file is the commit after it). Never amend or rebase. Worktree `..\orch-072b2`,
`CARGO_TARGET_DIR=<worktree>\target`. Scratch `%TEMP%\orch-scratch\072b2\mut\` (equal to
52abfb6's `src` and `docs/phone-client-protocol.md`) and `%TEMP%\orch-scratch\072b2s2\`: delete
both once slice 2 is accepted. Tests green after the last edit: yes.

## For the review: every commit since 6ed2d85 (oldest first)
2cbf8d5 response caps (RESPONSE_CAP router check, max_bytes, message clip and text route) ·
1878b4a docs (5th session) · 708c891 /state serves its own workspace's Needs you (0.7.1
isolation bug) · 383efaa /state and /snapshot caps · 14ec1ec MED 1 taint::mark trusts no
incoming key · 28a2390 MED 2 app notes and imports never "you" · 52e29cd MED 3 chat by
intent only for pre-0.7.2b phones · c52ddc4 LOW instance.json vs quit · e5c2f74 docs (6th
session) · ef775ff MED 4 DeltaScrub is a TurnScrub · b8e23d1 X7 compile-fail probes and the
ClientProof literal scan · 5a42b8d docs LOW (ClientProof types) · 629bff3 queue
`too_large` · ab3be38 media (ids, checked fetch with ranges, uploads) · 4f3df15 no PC paths
in v1 bodies, `ws` always the id · 52abfb6 the limits-table and id-charset tests.

## Done this session (L1, real router over real TCP; no scratch-instance run)
| Commit | Item | Tests | Mutations |
|---|---|---|---|
| ef775ff | MED 4: `DeltaScrub` wraps `TurnScrub` (`push_part`, `end` returns the part); 3 cut-scan rows gone | `a_part_change_keeps_the_old_tail_as_context_for_that_turn_only` | S7–S10 |
| b8e23d1 | X7: probes `.into()` (E0277) and `.with_note` (E0599) on a chat proof, two controls; literal-site scan | `client_proof_literals_are_only_the_known_sites`, `chat_proof_compile_fail` (ignored, run: passed) | X7a–X7c script; X7d, X7e by hand vs the ignored test |
| 5a42b8d | docs LOW: the two ClientProof types | doc only | — |
| 629bff3 | queue `too_large` (`queue_item_too_large`: stored item as JSON over 512 KiB) | `an_oversized_queue_item_is_too_large_and_refuses_every_intent` | Q1–Q5 |
| ab3be38 | media: `v1_media.rs` | `v1b2_media_tests` (3) | MD1–MD7, MU1–MU10 |
| 4f3df15 | no PC paths (`v1_routes::unpath`); exception: queue attachments (hashed) | `no_v1_body_carries_a_filesystem_path` | PA1–PA7 |
| 52abfb6 | limits table, sums, id charset (`queue:`/`manual:` need ids allowed) | `v1b2_limits_tests` (3) | LT1–LT6 |

Orchestrator decisions this session (2026-11-29, as relayed; recorded in api-design and
phone-client-protocol): need ids `queue:<item>`/`manual:<item>` keep their `:` (doc fix, the test
allows exactly those; plain and `%3A` both work); `ws` is the workspace id everywhere and no
v1 body carries a PC path, the one exception being a queue item's attachment paths (hashed
by `payload_hash`); 0.7.3 item: "payload_hash v2 hashes attachment name + sha256 instead of
the PC path, then drop paths from v1".

## Evidence block at 52abfb6
```
tests:        ORCH_UI_TESTS=hidden cargo test -j4 -- --test-threads=4 at 52abfb6: 347 passed,
              0 failed, 8 ignored. chat_proof_compile_fail -- --ignored: passed at b8e23d1.
              Mutations this session: S7-S10, X7a-X7e, Q1-Q5, MD1-MD7, MU1-MU10, PA1-PA7,
              LT1-LT6: 44 of 44 killed (MU3 survived once; test fixed, re-run killed).
              Earlier mutations not re-run except P1-P5 (killed, run by an id collision).
clippy:       cargo clippy --all-targets -- -D warnings at 52abfb6: 50 error lines, all
              pre-existing (none on a touched line).
docs:         api-design (ClientProof types, too_large, Media, No filesystem paths, limits
              as built, §2 416, 0.7.3 item), phone-client-protocol (§6 rows, §7, §8), this file.
human-check:  L1 for everything. No scratch-instance (L3) run; no phone has fetched media.
```

## Open items (not slice 2's to fix)
- A whole SSE event has no size cap beyond its fields' 8,000-byte clips (the §7 row claimed
  64 KiB with nothing behind it; the row was corrected).
- Uploads are in memory: after a restart an upload can't be attached by its id (its file
  is swept after 24 h).
- Queue items still serve attachment paths until 0.7.3's payload_hash change.
- Media from a workspace under a junction, a subst drive or a share is refused (fail
  closed: the final path must equal the stored path).
- Not verified: no L3 run of anything in slice 2; the "from the app" label and the quit
  path (sixth session) are still L0.

---

# Handoff: API 0.7.2b slice 2 (2026-11-29, builder 072b2, sixth session)

State: slice 2 BUILDING on `api-072b2-s2` (**not complete**). A reviewer has
c0a121b..6ed2d85; never amend or rebase under it. Commits since 6ed2d85: the table below
and the fifth session's 2cbf8d5, 1878b4a. Worktree `..\orch-072b2`,
`CARGO_TARGET_DIR=<worktree>\target`. Scratch `%TEMP%\orch-scratch\072b2\mut\` (a tree
copy with its own `target\`; now equal to HEAD's `src`) and `%TEMP%\orch-scratch\072b2s2\`
(messages, logs). Tests green after the last edit: yes.

## How this session tested each commit
Each commit's full suite, mutations and clippy ran in `mut\` holding exactly that commit's
files (copied in one commit at a time, then `cmp` against the worktree), while the
worktree held later uncommitted work. Mutations: `python -I docs/qa/mutate-072b2-slice2.py
"$(cygpath -w "$M")" <ids>` (the script now reports a hang as TIMED OUT, never killed).

## Done this session (L1, real router over real TCP; no scratch-instance run)
| Commit | Item | Tests | Mutations |
|---|---|---|---|
| 708c891 | `/state` served the **window's** workspace's Needs you (0.7.1 isolation bug) | `state_serves_its_own_workspaces_needs_not_the_windows` | W1 |
| 383efaa | `/state`, `/snapshot` caps (`cap_embedded`); `/state` rows were raw (task list unclipped) | `state_and_snapshot_cap_their_lists`; caps-all now expects `/state` served, snapshot (agent ledger) refused | D1–D8, C9 |
| 14ec1ec | review-072s2a MED 1: `taint::mark` trusts no incoming `tainted`/`origin` | `mark_trusts_no_incoming_tainted_or_origin`, `agent_json_with_its_own_tainted_or_origin_is_marked_anyway` | T7–T12 |
| 28a2390 | MED 2: app notes (`app-note`) and imported turns (`imported`) never "you"; source scan of every `"you"` | `app_notes_and_imported_turns_are_never_you`, `every_you_in_the_code_is_listed` | Y1–Y4 |
| 52e29cd | MED 3: `chat_intent_only` startup migration for phones paired before 0.7.2b | `a_phone_paired_before_0_7_2b_gets_chat_by_intent_only_at_startup` | M1–M4 |
| c52ddc4 | LOW: instance.json writer vs quit (`config::Landing`) | `no_write_lands_after_quit_removed_the_file` | L1–L2 (+ I1–I5 re-run, I4 retargeted) |

## Evidence block at c52ddc4
```
tests:        ORCH_UI_TESTS=hidden cargo test -j4 -- --test-threads=4 at c52ddc4's tree: 337
              passed, 0 failed, 8 ignored. Mutations this session: W1, D1-D8, C9, T7-T12,
              Y1-Y4, M1-M4, L1-L2, I1-I5: 31 of 31 killed (after the retargets named in
              each commit). Earlier S/O/P/N/R/C not re-run except C9.
clippy:       cargo clippy --all-targets -- -D warnings at c52ddc4's tree: 50 error lines,
              all pre-existing (none on a touched line).
docs:         api-design (§3.2 fix, caps as built, Origin and taint fixes, Chat by intent
              only migration, instance.json), phone-client-protocol §7 and §10, this file.
human-check:  L1 for everything. No scratch-instance (L3) run.
```

## Next (slice 2), in order
1. **review-072s2a MED 4** (dup code): `DeltaScrub` (src/api/v1_events.rs) copies
   `events::TurnScrub`'s context-skip logic. Plan: give `OpenTurn` a `part` field and
   `TurnScrub` a `push_part(ws, thread, turn, part, n, text, hold, scrub)` (a part change
   sets `ctx = held.len()` for that turn only) and `end` returning the part; `push` calls
   `push_part` with part 0. `DeltaScrub` becomes a wrapper holding a `TurnScrub` that
   drains `take_notes` into `config::log_line` ("v1 events: …"). Difference to keep in
   mind: on `n == 1` for a tracked turn TurnScrub restarts it, DeltaScrub drops it (turn
   ids are the phone's; either is safe, held text is never sent unflushed). Then remove
   the three `api/v1_events.rs` rows from `vault::cut_scan_tests::ALLOWED` (stale entries
   may fail that test). Keep `v1_stream_tests` and S8 green; re-run S7–S9.
2. **LOW docs:** api-design 0.7.2b "What 'you' chat can't do" item 1 (line ~1600) says each
   decision function takes `ClientProof<Intent<Kind>>`; the code has two types,
   `ClientProof` (= `<Signer>`) and `ClientProof<Chat>`. Also §6 item 1 (~1139) says
   `ClientProof<Intent>`. Make both match the code.
3. **LOW X7** (`chat_proof_compile_fail`, v1b2_tests.rs ~214, `#[ignore]`): add probes
   `fn cf_probe3(p: ClientProof<Chat>) -> ClientProof { p.into() }` and
   `p.with_note("x")` on a Chat proof (both must fail to compile), and a source test that
   `ClientProof {` literals in api/auth.rs are only the six known sites (lines ~94, 102,
   359, 442, 463, 481) and that no `impl From`/`Into` for `ClientProof` and no
   `transmute` exists in src. Run the ignored test once (about 35 s warm).
4. **Queue `too_large`** (fourth-session plan item 5; unchanged).
5. **Media** (plan item 6; not started) and ranges for `attachments/{name}?size=full`.
6. **Limits-table test** (plan item 7), now also `STATE_*_MAX` in v1_routes.rs.

## Not verified
- No scratch-instance (L3) run of anything this session. The quit path (main.rs event
  loop) and the "from the app" label in ui/app.js never ran (L0).
- 14ec1ec's clippy ran before its last, test-only edit (the stream check in the router
  test); the suite ran after it.

## Gotchas found this session
- `state_json_in(ws)`'s `needs` is the **window's** workspace (`needs_push`): never take
  `needs` from it for a given workspace; use `needs_json(ws)`.
- A mutation that disables the only progress step of a loop (`while false`) hangs the
  test; the script now times out at 900 s and says TIMED OUT.
- A mutation entry must name the test that sees the change: T11 first named a test that
  reads the hub, not `/events`, and survived.
- The app audit log is read-only between writes: a test that edits it calls
  `queue::set_readonly(p, false)` first.
- A `Vec::truncate` trips `vault::cut_scan_tests`: allowlist it with a reason.
- Python patch scripts through Git Bash failed twice on `\"` patterns: use the Edit tool
  for anything with a backslash (playbook rule 16, again).

---

# Handoff: API 0.7.2b slice 2 (2026-11-29, builder 072b2, fifth session)

State: slice 2 BUILDING on `api-072b2-s2`. A reviewer has c0a121b..6ed2d85; this session's
commits sit on top (never amend or rebase under it). Code commit and this file: see the
last log line. Worktree, target dir, scratch as below (scratch `mut\` refreshed to this
session's `src`). Tests green after the last edit: yes.

## Done this session (L1, real router over real TCP; no scratch-instance run)
| Item | Tests | Mutations |
|---|---|---|
| `RESPONSE_CAP` router check (`v1::cap_check`, 500 `response_too_large` + log line) in v1.rs, v1_intents.rs, `tagged` | `every_route_answers_at_most_the_response_cap` | C1, C9 |
| `max_bytes` / `Ctx::fit` / `Ctx::page` on the 10 list routes | `max_bytes_pages_whole_entries_and_always_keeps_the_first` | C2–C4 |
| message clip (`events::clip_message`, escape-aware) + text route | `a_long_message_is_clipped_in_the_list_and_whole_through_the_text_route` | C5–C8, C13 |
| too-long Needs entries clipped; JSON size counts as too long | caps tests + `too_long_for_phone_is_one_rule_for_every_intent` | C10, C11 |
| bug: `GET /needs` served no entries (read an object as a list) | `every_route…` (asserts entries) | C12 = the old code |
| search hits' `key`/`snippet` tainted (found by the taint test once a message existed) | `every_agent_written_field_is_listed_as_tainted` | none new |

Not exercisable by a test: the `cap_check` in v1_intents.rs (no intent reply comes near
768 KiB); it's the same helper as the router's. `api-design` 0.7.2b "Response size caps"
has an as-built block; `phone-client-protocol` §7 rows and §8 `response_too_large`.

## Next (slice 2), in order
1. **`/state` and `/snapshot` caps** (plan item 4 below). Today both answer
   `500 response_too_large` when over (the caps test asserts that for `/state`: change that
   assertion to 200 + `lines_more` when you build it, and keep C9 killed by another body,
   e.g. a queue item over the cap via `GET …/queue/{item}`, which is also `tagged`).
2. **Queue `too_large`** (plan item 5): listed items aren't bounded yet; an item over
   `PHONE_HASHED_MAX` as JSON → `too_large: true` + `clip_fields` + `fields_clipped`, the
   intents in `v1_intents_app.rs` refuse `409 too_long_for_phone`. Reuse
   `v1b_app::mark_too_long`'s shape. Then the limits test asserts
   `PHONE_HASHED_MAX + ENVELOPE_RESERVE + taint margin < RESPONSE_CAP`.
3. Media (plan item 6), including ranges for `attachments/{name}?size=full` (it still
   reads the whole file: design says ranges of ≤ 768 KiB, a request without `Range` gets
   the first 768 KiB as 206). One range helper for both.
4. Limits-table test (plan item 7), adding `MAX_BYTES_MIN`, `ENVELOPE_RESERVE`,
   `events::MESSAGE_TEXT_MAX` / `_ESCAPED_MAX` / `MESSAGE_SERVED_MAX`,
   `v1_routes::TEXT_PIECE_MAX` / `_ESCAPED_MAX`.

## Evidence block at 2cbf8d5
```
tests:        ORCH_UI_TESTS=hidden cargo test -j4 -- --test-threads=4 at 2cbf8d5: 329 passed,
              0 failed, 8 ignored. Mutations C1-C13 13 of 13 killed (C11 survived once, test
              fixed, C11/C1/C9/C12 re-run killed). Earlier R/T/S/O/P/I/N not re-run.
clippy:       cargo clippy --all-targets -- -D warnings at 2cbf8d5: 51 error lines, all
              pre-existing (none on a touched line).
docs:         api-design (§2 500 row, "Response size caps" as built), phone-client-protocol §7, §8,
              this file.
human-check:  L1. No scratch-instance (L3) run.
```

## Gotchas found this session
- A list test that only reads the first page can't see an oversized entry on a later one
  (C11 survived that way): follow the cursor to the entry you planted.
- `GET /needs` had served no entries since it was built (`needs_json` is an object, read
  as a list); nothing tested its contents.

---

# Fourth session (kept for its plan)

State: slice 2 BUILDING on `api-072b2-s2`, code HEAD 66fdc4a (this file is the commit
after it). `api-072b2` untouched. Worktree, target dir and scratch as in the third session
below (scratch `mut\` was refreshed to 66fdc4a's `src`). Tests green after the last edit:
yes. Rules for this work: Opus high (signing/auth), and every item gets a regression
test and real mutations (`docs/qa/mutate-072b2-slice2.py <copy> <ids>`; pass the copy as
a Windows path, e.g. `"$(cygpath -w "$TEMP")/orch-scratch/072b2/mut"`).

## Done this session (L1, real router over real TCP; no scratch-instance run)
| Item | Commit | Tests | Mutations |
|---|---|---|---|
| revoked_client probe: one `401 bad_signature` (fixed `auth::SIG_REFUSED`) for unknown / unverified / no sign_key / any bad signature; `revoked_client` and `stale_ts` only after a valid signature; revoked ids and every bad signature draw from the unknown-id bucket | 0fad29f | `v1b2_probe_tests` (3) | R1–R9, 9 of 9 |
| per-object `tainted` lists (`api::taint::mark` in the router, `tagged`, events) | 66fdc4a | `taint::tests` (2), `v1b2_taint_tests` (1, fills every GET route) | T1–T5, 5 of 5 (T6 equivalent, removed) |

Orchestrator decisions this session (2026-11-29, as relayed; recorded in api-design):
- the probe: one code, as built above; the remaining pre-signature "id exists" oracles
  (intent body format, grant, decisions switch; request-auth body cap) are **left for
  0.7.3** ("client ids aren't secret");
- caps point 1: a page always holds at least its first entry;
- caps point 2: clip every other string field of a served message to 8,000 bytes via
  `events::clip_cut` (redaction first) and set `fields_clipped: true`;
- caps point 3: the router checks every v1 body against `RESPONSE_CAP`; an oversized body
  becomes `500 response_too_large` plus a log line, never sent cut short.

## Next (slice 2), with a worked-out plan
1. **RESPONSE_CAP (768 KiB) in the router.** Three places produce v1 JSON bytes:
   `v1.rs` (`Reply::Json`, after `taint::mark` + `v1_scrub`), `v1_intents.rs` (same), and
   `v1_routes::tagged` (`/state`, `/snapshot`, before the 304 check is fine). Put one helper
   next to `err_response` that turns bytes over the cap into `500 response_too_large`
   (route named in the message) and logs a line; call it in all three. Add the code to
   api-design §2 (500 row) and phone-client-protocol §8. Don't store an oversized reply as a nonce
   reply. Raw file routes (`attachments/{name}`, media) are capped by ranges, not here.
2. **`max_bytes`** on `messages, threads, needs, queue, questions, queued, search,
   schedules, lines, money` (`setting-requests` has no route yet: 0.7.3). Parse once
   (helper on `Ctx`): absent = 768 KiB; outside 16 KiB..768 KiB = `400 bad_request`
   (strict). Measure each entry **after** `taint::mark` and `v1_scrub` (mark is
   idempotent: a marked object is skipped), keep a reserve (~1 KiB) for the envelope,
   stop at the last whole entry that fits, **always keep the first entry** (point 1), and
   return `next_cursor`. Only `queue` and `messages` page today; `needs` serves
   `{open, snoozed}` objects and the others `next_cursor: null`: they need an index
   cursor (as `queue` does: `cursor=<offset>`). `messages` pages by mid: the next page is
   `after=<last mid>`/`more: true` (check `hub.page`'s direction before reusing it).
3. **Message text** (`messages` and `message_created`): `text` over 256 KiB is cut to its
   first 256 KiB on a char boundary through the redaction-safe cut (`vault::redact_clip`,
   gotcha in playbook §16: never slice free text) with `text_clipped: true`; every other
   string field over 8,000 bytes via `events::clip_cut` and `fields_clipped: true`
   (point 2). Do it in one function next to `events::tag_origin` and call it where that is
   called. New route `GET …/threads/{t}/messages/{mid}/text?offset=` (scope read, row in
   `ROUTES` + `IPC_COVERAGE` if that table needs it): pieces of at most 512 KiB from
   `offset` (bytes; snap to a char boundary, 400 on a bad offset), `{mid, offset, text,
   next_offset|null, total}`; redaction: run `v1_scrub` over the whole text first, then
   cut (a cut must not split a secret). Test: a 300 KiB message is clipped in the list and
   whole through the text route (pieces joined == the scrubbed stored text).
4. **`/state` and `/snapshot`**: count caps threads 200, pending items 100, Needs you 100,
   lines 50, `"<list>_more": true` when cut; text fields at most 8,000 bytes. **Careful:**
   pending queue items and Needs you entries carry hashed fields (payload, summary, tldr,
   title/tldr/why…). Clipping them in `/state` is fine only because the phone signs from
   the item routes, so mark any clipped entry `fields_clipped: true` (the phone must
   then fetch the item before showing a Face ID card). Then a byte pass: while the body is
   over the cap minus a reserve, drop the last entry of the largest list and set its
   `_more`. The snapshot test compares v1 with `feed_snapshot` (legacy): cap only v1's copy,
   and keep the legacy `rev` rule in `tagged` as it is.
5. **Queue item `too_large`**: an item whose served object would pass 512 KiB
   (`PHONE_HASHED_MAX`, `src/app/v1b_app.rs:19`) is listed with `too_large: true`, its
   long fields clipped (`fields_clipped`), and every intent on it gives
   `409 too_long_for_phone` (find the decide/revise/done checks in
   `src/app/v1_intents_app.rs`; reuse the Needs you rule's shape, `too_long_for_phone`).
   Then make `PHONE_HASHED_MAX` agree with the cap: 512 KiB + envelope must stay under
   768 KiB (assert it in the limits-table test).
6. **Media** (design "Media: fetch and upload"): not started. Pieces that exist:
   `events::media_id`, `Hub::record_media` / `media_keys_of`, `mcp::MEDIA_EXTS`, upload's
   row in `CHAT_REQ_STILL_OK`. Feature `Win32_Storage_FileSystem` is on for
   `GetFileInformationByHandle` (link count).
7. **Limits-table test**: read phone-client-protocol §7, compare with the constants (RESPONSE_CAP,
   max_bytes bounds, 256 KiB text, 512 KiB pieces, 8,000-byte fields, PLAN_ITEMS_MAX /
   PLAN_ITEM_MAX, PHONE_HASHED_MAX, body caps, rate limits, NONCE_CAP), and check every
   server-made id against `[A-Za-z0-9_.-]`.
8. Test for the caps (design "Tests (0.7.2b)"): fill every route with oversized data and
   assert every body is at most `RESPONSE_CAP`; mutation "raise RESPONSE_CAP in the router
   but not in the lists" must fail it.

## Evidence block at 66fdc4a
```
tests:        ORCH_UI_TESTS=hidden cargo test -j4 -- --test-threads=4 at 66fdc4a: 326 passed,
              0 failed, 8 ignored. Mutations this session: R1-R9 9 of 9, T1-T5 5 of 5 killed
              (T6 equivalent, removed); earlier S/O/P/I/N 26 of 26 not re-run.
clippy:       cargo clippy --all-targets -- -D warnings at 66fdc4a: 51 error lines, all
              pre-existing (none in a touched line).
docs:         api-design (§1.3 step 7, §1.6 check order, §1.7, §2, 0.7.2b "Probing client
              ids", "Origin and taint" as built), phone-client-protocol §8 and §10, this file.
human-check:  L1 for both items. No scratch-instance (L3) run.
```
`cargo fmt` isn't used in this repo (it would reformat every file); not run.

---

# Third session (kept for its notes)

State: slice 2 BUILDING on `api-072b2-s2`, HEAD in the last log line below (base f6903eb).
`api-072b2` untouched (still cdd75c1, under re-review). Worktree `..\orch-072b2`, with
`CARGO_TARGET_DIR=<worktree>\target`. Scratch: `%TEMP%\orch-scratch\072b2\mut\` (tree
copy with its own `target\`; refresh it with `cp -r src Cargo.toml` from the worktree, or
`git archive HEAD | tar -x`) and `%TEMP%\orch-scratch\072b2s2\` (commit messages, logs).
Delete both when slice 2 is accepted.

## Done this session (all L1, real router over real TCP; no scratch-instance run)
| Item | Commit | Tests | Mutations (`docs/qa/mutate-072b2-slice2.py`) |
|---|---|---|---|
| Part 1 mutations owed | 7376b2c | `deltas_carry_their_part_and_n_keeps_rising` tightened | S1–S9 (S8 retargeted to the v1 part change; S9 is the /ws line the handoff's S8 named) |
| origin/tainted | b0be664 | `every_message_says_its_origin_and_taint` (22 cases) | O1–O6 |
| plan + plan_changed | dda144f | `the_task_list_is_served_clipped_and_plan_changed_carries_it` | P1–P5 |
| instance.json, install_id, lint/cut-scan fixes | see log | `config::atomic_tests` (4), `meta_and_strict_auth` | I1–I5, N1 |

Notes on what was built (recorded as built in api-design):
- `events::origin_of` / `tag_origin` / `tainted`; fixed notices are `events::NOTICE_*` and
  app.rs uses the constants. `xws:<ws>/<session>` is served as `xws:<ws>` (the design's form).
- The plan is the `update_plan` MCP tool's list (`store.plans`), not TodoWrite.
  `app::v1_plan` clips it; `v1_routes::served_row` replaces the raw list the window's rows
  carried into `GET …/threads` and `GET …/threads/{t}` (they leaked it unclipped before).
- `config::write_atomic(path, text, budget)` never writes in place; main.rs runs
  `write_atomic_until_landed` on its own thread (Needs you heads-up once while held).
  Cargo.toml gained the windows-sys feature `Win32_Storage_FileSystem` (MoveFileExW).

## Next (slice 2, not started)
| Item | Next step |
|---|---|
| RESPONSE_CAP (768 KiB), `max_bytes` on the 11 list routes, message `text` 256 KiB + `text_clipped` + `GET …/messages/{mid}/text?offset=`, capped `/state` and `/snapshot` lists, queue item `too_large` | Design "Response size caps". Three open points, below: wait for the orchestrator's decision on each before building them. Then make `PHONE_HASHED_MAX` agree with the cap. |
| Media ids, fetch, upload | Design "Media". Nothing in ROUTES yet (only the upload row in `CHAT_REQ_STILL_OK`). Existing pieces: `events::media_id` (canonical lowercase path), `Hub::record_media` / `media_keys_of` (transcript → files index), `mcp::MEDIA_EXTS`. Link count needs `GetFileInformationByHandle` (feature `Win32_Storage_FileSystem` is now on). |
| Limits table test | phone-client-protocol §7 already has the table; the test should read it and compare with the constants once RESPONSE_CAP/media/upload constants exist, and check every server-made id against `[A-Za-z0-9_.-]`. `PLAN_ITEMS_MAX`/`PLAN_ITEM_MAX` are exported under `#[cfg(test)]` for it. |
| Per-object `"tainted": [...]` lists | **In scope for slice 2** (the orchestrator, 2026-11-29, as relayed). From api-design 0.7.2b "Origin and taint on every message (external review C11)" ("Every other v1 body keeps the per-field `"tainted": [...]` list") and `docs/phone-client-protocol.md` §10 (the field list: question text and option labels, permission `tool`/`input`, Needs you title/tldr/why/steps, queue payload/summary/tldr/line/command/attachment names, `capacity.note`, money and line notes, schedule messages, notes and lessons bodies, task list items, agent-made thread names, media captions, inbox/upload names, setting-request reasons and values, event `text`). None exist in code today. Done when each v1 object carrying such a field lists it, with a test that an agent-written field is marked (and a mutation that drops a list entry fails it). |
| `revoked_client` answered before the signature (external red-team review) | **Separate small commit for 0.7.2b** (the orchestrator, 2026-11-29, as relayed). See "revoked_client probe" below. |
| Model choice, QR pairing | out of scope (orchestrator, 2026-11-29) |

### revoked_client probe (external red-team review; the orchestrator's brief, 2026-11-29)
**Problem:** an unauthenticated caller can learn whether a client id is revoked: the server
answers `401 revoked_client` before it checks the signature. The red team cited
auth.rs:349-357 (cdd75c1). On `api-072b2-s2` the checks are `Guard::precheck`
(src/api/auth.rs:307, request auth) and `Guard::intent_precheck` (src/api/auth.rs:380,
intents).

**The fix as briefed:**
- check the signature first, with the stored key, even when the client is revoked;
- return `revoked_client` only after a valid signature;
- unknown ids, revoked clients with a bad signature, and bad signatures all get the same
  401;
- add a test and a mutation, in a separate small commit.

**Things to know before building it:**
- Both prechecks run **before the body is read**, so an unknown or stale request costs no
  upload. The signature covers the body hash, so it can't be checked there. The revoked
  check has to move into the post-signature step (`Guard::finish` for request auth, and the
  intent path's verify step). A revoked client's requests then upload their body before
  being refused. That is fine: they are rate-limited like any known id.
- **"The same 401" changes the error list.** Today an unknown id gets `unknown_client` and
  a known id with a bad signature gets `bad_signature`. That difference alone already tells
  a caller whether an id exists, revoked or not. Sending the same 401 for all three changes
  the registry in api-design §2 (line 847) and `docs/phone-client-protocol.md` §8. Confirm the
  single code with the orchestrator before building. Proposed: `401 bad_signature` with one
  fixed message.
- **Two more checks answer before the signature,** with the same kind of leak:
  `c.unverified` (gives `unknown_client` with a different message) and `stale_ts`, which a
  known id reaches while an unknown one doesn't. Name both in the question to the
  orchestrator, and fix them in the same commit if the orchestrator agrees.
- The unknown-id bucket (`take("?", …, UNKNOWN_LIMIT)`) should stay. If revoked ids now
  pass precheck, check that a revoked id can't be used to dodge it.
- **Test:** for both request auth and intents, an unknown id, a revoked client with a bad
  signature and a live client with a bad signature give byte-identical bodies (apart from
  `request_id`). A revoked client with a valid signature gets `revoked_client`.
  **Mutation:** put the revoked check back before the signature (in each precheck); the
  test must fail.

### Response caps: three open points (for the orchestrator to decide)
The design doesn't say what happens in these cases. Each has a recommendation.

1. **One entry bigger than `max_bytes`.** `max_bytes` can be as low as 16 KiB, and one
   message can be up to 256 KiB (its text served whole). A page that only takes entries that
   fit would return none, and the client could never get past it.
   **Recommendation:** a page always holds at least its first entry, even when that entry is
   over `max_bytes` (entries are bounded by point 2, so the body still stays under the
   768 KiB cap). Alternative: return `413 max_bytes_too_small` with the size needed, which is
   stricter but makes the phone retry.
2. **Message fields other than `text`.** The design caps only a message's `text` (256 KiB).
   Other fields can be far larger: a `tool_use` `input` (a Write tool call with a whole file
   in it) can be megabytes, so one message alone could break the 768 KiB cap.
   **Recommendation:** clip every other string field in a served message to 8,000 bytes,
   the same rule events already use (`events::clip_cut`, with redaction first), and mark
   the message `fields_clipped: true`. None of these fields is hashed or signed, so clipping
   is safe. The full value stays in the transcript, as it does for events today.
3. **A body still over the cap.** If a route someone adds later (or a bug) produces a body
   over 768 KiB anyway.
   **Recommendation:** the router checks every v1 body against `RESPONSE_CAP`. An oversized
   body is replaced by `500 response_too_large` (with the route named) and a log line, and
   is never sent cut short. This is also what makes the design's mutation ("raise the cap
   in the router but not in the lists") testable.

## Evidence block at c187889
```
tests:        ORCH_UI_TESTS=hidden cargo test -j4 -- --test-threads=4 at c187889's tree: 320 passed,
              0 failed, 8 ignored. Mutations: docs/qa/mutate-072b2-slice2.py on a copy of that tree,
              26 of 26 killed (S1-S9, O1-O6, P1-P5, I1-I5, N1).
clippy:       cargo clippy --all-targets -- -D warnings: no finding on a touched line; the
              pre-existing findings remain (51 error lines).
docs:         api-design (origin, plan, instance.json as built; tainted-lists decision), this file.
human-check:  L1 for everything here. No scratch-instance (L3) run. instance.json under a real
              second reader process (Python open()) only simulated by a share-mode handle.
```

## Gotchas found this session
- `vault::cut_scan_tests` flags any slice like `x[4..]` on free text, even a prefix strip:
  use `strip_prefix`.
- Clippy's `manual_unwrap_or` fires on `Some(s @ ("a" | "b")) => s, _ => d` and its fix
  drops the filter (every value passes). Write `.filter(|s| matches!(…)).unwrap_or(d)`.
- A reader without delete sharing gets a sharing violation (os error 32) in the instant of
  a `MoveFileExW` over the file: a test reader (and the companion) must retry the open.
- b0be664 and dda144f each fail `cut_scan_tests` / clippy on their own; the fix commit after
  them makes the branch green. Review the range, not those two alone.

---

# Second session (kept for its notes; its "next" items are now the table above)

State: slice 1 FIX-REQUIRED -> fixes committed on `api-072b2` (HEAD cdd75c1), waiting for a
diff-only re-review. Slice 2 BUILDING on branch `api-072b2-s2` (HEAD d243ebd), which has the
slice-1 fixes merged in. Worktree `..\orch-072b2` (on `api-072b2-s2` at handoff). Scratch:
`%TEMP%\orch-scratch\072b2\` (tree copy `mut\` with its own `target\`, about 2.5 GB) and
`%TEMP%\orch-scratch\072b2s2\` (scripts, commit messages, logs): delete both when slice 2 is
accepted. Tests green after the last edit: yes (315 passed, 0 failed, 8 ignored).

**Branch rule:** the reviewer reviews `api-072b2` by hash. Add nothing to `api-072b2` except
fix commits for its findings. Slice 2 work goes on `api-072b2-s2`. Merge `api-072b2` into it
after each fix round, never the other way round, until slice 1 is accepted.

## 1. What this area is
- Slice 1 files: see the first part of this file's history (git log docs/handoff-0.7.2b.md).
- Slice 2 so far:
  - `src/api/auth.rs`: `ClientProof<K = Signer>`, markers `Signer` and `Chat`, `CHAT_KINDS`.
    `IntentGrant.kind`. `intent_consume` refuses chat kinds and `intent_consume_chat` refuses
    the rest.
  - `src/api/mod.rs`: `trait Actor`, implemented for `By` and `ClientProof<Chat>`. Only
    `need_answer` and `need_answer_in` take `&dyn Actor`.
  - `src/api/v1_intents.rs`: `ICtx::consume_chat`. `chat`/`op_*` use it.
  - `src/api/routes.rs`: `CHAT_REQ_STILL_OK` and `chat_needs_intent`. `src/api/v1.rs` gates
    request auth on them.
  - `src/app/clients_app.rs`: `chat_intent_only` default at confirm (`kind == "phone"`), the
    `CLIENT_CHAT_INTENT` audit line, `clients_verify` override, and
    `client_set_chat_intent_only(&WindowSeal, ...)`. The IPC op is in main.rs, the toggle in
    ui/app.js, and the row is in `IPC_COVERAGE`.
  - `src/events.rs` turns `(turn_id, n, part)`, with `part` +1 on `message_start`.
    `src/api/v1_events.rs` `turn_delta.part`. `DeltaScrub` treats the last part's held tail
    as context (`ctx`).
  - Tests: `src/api/v1b2_tests.rs` (7, one #[ignore]d compile-fail check),
    `v1_events::tests::deltas_carry_their_part_and_n_keeps_rising`.

## 4. In progress / next (slice 2)
| Item | Level | Next step |
|---|---|---|
| ClientProof<Chat>, chat_intent_only, turn_delta.part | L1 | **mutations not run yet**: write `docs/qa/mutate-072b2-slice2.py` (list below), run, then docs (api-design as-built notes) |
| origin/tainted on messages and message_created | L0 | see the rule below |
| plan + plan_changed | L0 | `GET …/threads/{t}` gains `plan`; find where the app stores a thread's task list (TodoWrite) |
| RESPONSE_CAP, max_bytes, message text route, capped /state and /snapshot, queue item too_large | L0 | then make `PHONE_HASHED_MAX` agree with the cap |
| Media ids, fetch (ranges, link count, junctions), upload (`POST …/threads/{t}/media`, already in `CHAT_REQ_STILL_OK`) | L0 | api-design "Media" |
| instance.json write fix | L0 | `config::write_atomic`; design "instance.json" with its tests and mutations |
| limits table + `install_id` in `GET /api/v1` | L0 | design "Documented limits"; `meta()` in v1.rs |
| Model choice | out of scope | the orchestrator: separate decision (2026-11-29) |

**Slice 2 part 1 mutations to write and run** (each must fail its test):
S1 drop the `chat_intent_only` gate in v1.rs -> `chat_intent_only_refuses_every_request_auth_chat_write`;
S2 default off at pairing (`pairing.kind == "phone"` -> `false`) -> `chat_intent_only_is_on_for_a_phone…`;
S3 drop the `clients_verify` record override -> `…cant_be_changed_over_the_api_or_in_state_json`;
S4 add `("POST", "/workspaces/{ws}/threads/{t}/messages")` to `CHAT_REQ_STILL_OK` -> both chat_intent tests;
S5 drop the `CHAT_KINDS` refusal in `intent_consume` -> `a_chat_intent_yields_only_the_chat_proof`;
S6 drop the refusal in `intent_consume_chat` -> the same;
S7 no `part += 1` on message_start -> `deltas_carry_their_part_and_n_keeps_rising`;
S8 no `e.ctx = e.held.len()` on a part change -> the same.
Compile-fail: `ORCH_UI_TESTS=hidden cargo test chat_proof_compile_fail -- --ignored` (passed once,
35 s with a warm `target\compile-fail`).

**Origin rule (worked out, not built).** `kind: user`: sender `you` -> `you`, `client:<fp>` and
`xws:<…>` as they are (`xws:{name}/{session}` from xws_app.rs:276), anything else (`app`,
`threads`, `orchestrator`, `handoff`, `handoff-resume`, `schedule`, `setup`) -> `agent`. Every
other kind (`text`, `tool_use`, `tool_result`, `result`, `xws_result`, media) -> `agent`.
`notice` -> `system` **only** for the app's fixed texts ("stopped", "new conversation",
"reopened: it has new work", "won't continue by itself after the usage limit resets");
any notice with variable text -> `agent`. Many notices embed agent text (`📌 Added to Needs
you: {tldr}`, `failed: {e}`, the "went back to waiting" reason, the resolve note), and
`tainted: false` is only for `you` and `system`, so this fails closed. Nothing stores
`buyer` yet: check lines.rs before claiming it. Record the rule in api-design as built.

## 6. Evidence block
```
tests:        ORCH_UI_TESTS=hidden cargo test -j4 at d243ebd: 315 passed, 0 failed, 8 ignored.
              Slice-1 fixes (api-072b2 cdd75c1): 15 of 16 killed, F2 survives (unreachable), docs/qa/mutate-072b2-fixes.py; slice-1 M13/M18/M25 3 of 3. Slice-2 part 1: NOT run (see the list in section 4).
clippy:       cargo clippy --all-targets -- -D warnings at cdd75c1: NOT clean, the same 56 pre-existing findings; none on a touched line. Not run at d243ebd.
docs:         api-design (§1.5 routing, chat_op table, 409 registry, need_answer note),
              phone-client-protocol (chat_op table, errors), this file.
human-check:  L1. The chat_intent_only toggle in ui/app.js is L0 (never rendered).
```

## 7. Not verified
- The "Chat by phone signature only" toggle (ui/app.js): never rendered or clicked.
- No scratch-instance (L3) run of anything in slice 2 or the fixes.
- `client_set_chat_intent_only` over the real IPC path: only called directly (test_seal).
- The audit log isn't integrity-checked (§1.8): an agent that edits both state.json and
  audit.log can still turn chat_intent_only off. Same limit as the enrolment record.

## 8. Gotchas found
- A Python patch script that opens a file without `encoding="utf-8"` writes cp1252 on
  Windows: `§` became byte 0xA7 and rustc refused the file. Use the Edit tool, or always
  pass `encoding="utf-8", newline=""`.
- `ClientProof<Chat>` has an inherent `name()` (the client's name) and `Actor::name()`
  ("user"): method syntax picks the inherent one. Call `Actor::name(p)` explicitly (a
  test caught `by: "client 41"`).
- A phone paired without `decide` has no native Allow, so it can't sign any intent (401):
  scope tests for chat_op need a read+decide phone.
- Write rate limit is a burst of 6, then 2 a second: a test making many request-auth writes
  retries on 429 (`req_paced` in v1b2_tests.rs).

## 9. Shared state left behind
Worktree `..\orch-072b2` (both branches), scratch dirs above. No processes, ports or instances.

---

# Earlier: slice 1 handoff (first session)


State: slice 1 IN REVIEW (submitted after this file's commit). Branch `api-072b2` in worktree
`..\orch-072b2` (base `60c1f97`, merged with main `7724df5` in `61b9606`). Code HEAD
`4ad6882`; this file and the mutation script update are the last commit. Scratch:
`%TEMP%\orch-scratch\072b2\` (a tree copy `mut\` with its own `target\`, about 2-3 GB;
delete when slice 1 is accepted). Tests green after the last edit: yes (300 passed).

**No commits on `api-072b2` until the slice 1 verdict** (playbook §3). Slice 2 goes on a new
branch from `api-072b2` (or from main once slice 1 lands).

## 1. What this area is
- `src/api/intents.rs`: every kind, label and field list (pure); `question_hash`,
  `typed_questions`, `kill_all_parts`, `chat_op_parts`, `thread_create_ref`.
- `src/api/v1_intents.rs`: the intent routes. `ICtx::pick` is the server picking the kind on
  the two two-kind routes; `ICtx::kind()` fails closed if a two-kind route didn't pick.
  `ws_chat()` = chat + decide + switch.
- `src/api/routes.rs`: `ROUTES` (0.7.2b rows via `b2(...)`), `second_kind` (the two listed
  exceptions), `kinds()`.
- `src/app/v1b_app.rs` (new): permission prompts (`PermPrompt`, stored in
  `PendingQuestion.prompt`), the kill switch off, chat_op subjects, handoff,
  `mark_too_long` / `PHONE_HASHED_MAX`.
- Tests: `src/api/v1b_intent_tests.rs` (18), vectors in `src/api/vectors.rs` +
  `docs/api-vectors.json`, `tests/ref_signer.py`.

## 2. What is live
Nothing: committed on a branch, not merged, not released. Live = merge to main, release
0.7.2b, install.

## 3. How to run it safely
- `set CARGO_TARGET_DIR=<worktree>\target` then `ORCH_UI_TESTS=hidden cargo test -j4 -- --test-threads=4`.
- Vectors: `ORCH_WRITE_VECTORS=1 cargo test api_vectors` regenerates; then
  `python -I tests/ref_signer.py check` must pass. 0.7.2 vectors must stay byte for byte.
- Mutations: `python -I docs/qa/mutate-072b2-slice1.py <scratch copy of the tree> [M<n>...]`
  (never on the worktree itself).
- No scratch-instance (L3) run was done; tests run the real router over real TCP.

## 4. In progress / next
| Item | Level | Next step |
|---|---|---|
| Slice 1 (switch every kind, permission, kill_all, chat_op, vectors, rr2 LOW) | L1 | review verdict |
| Slice 2: media ids/fetch/upload | L0 | api-design 0.7.2b "Media" |
| Slice 2: RESPONSE_CAP, max_bytes, message text route, capped /state, /snapshot | L0 | "Response size caps"; then make `PHONE_HASHED_MAX` agree with the cap (now 512 KiB) |
| Slice 2: turn_delta.part, origin/tainted, plan + plan_changed | L0 | events.rs is shared with ws-redact (landed): keep edits small |
| Slice 2: chat_intent_only (on by default for "Phone (companion app)", test it) + ClientProof<Chat> | L0 | security: Opus high; the flag is set at pairing, and pairing code is frozen until the QR slice: ask the orchestrator how to set the default without touching pairing |
| Slice 2: model choice (`GET …/models`, backend/model/effort on POST …/threads) | L0 | today chat_op thread_create gives 400 for non-empty values after the signature check |
| Slice 2: instance.json write fix, limits table, `install_id` in `GET /api/v1` | L0 | design "instance.json", "Documented limits" |
| Pairing-view tick per workspace for the decisions switch | L0 | waits for the QR pairing slice |
| `orchestrator-api.md` v1 section | not done | it isn't in this repo; ask the orchestrator who updates it |

## 5. Requests in flight
- Waiting on: slice 1 review (fresh Opus high; auth/signing).
- Decisions already made (as relayed by the orchestrator, 2026-11-29, recorded in
  api-design §1.6): the server picks the kind on `POST …/needs/{id}/answer` from the stored
  entry; the phone's view travels in the body (`input_hash`, `resumes_hash`, `subject`).

## 6. Evidence block at `4ad6882`
```
tests:        ORCH_UI_TESTS=hidden cargo test -j4 at 4ad6882: 300 passed, 0 failed, 7 ignored.
              Mutations: 25 of 25 killed on the merged tree (4ad6882), docs/qa/mutate-072b2-slice1.py.
              ref_signer: 30 intent, 2 question_hash, 3 resumes_hash vectors rebuild and verify.
clippy:       cargo clippy --all-targets -- -D warnings: NOT clean, the same 56 findings as main
              per file (pre-existing, newer toolchain); none new.
docs:         api-design.md (0.7.2b, §1.6), phone-client-protocol.md (§4, §6), api-vectors.json, this file.
human-check:  L1. The development-workspace toggle in ui/app.js is L0 (never rendered).
```

## 7. Not verified
- The Settings toggle for a development workspace (ui/app.js): not rendered or clicked.
  Verify in a scratch instance on a hidden desktop, or by the user.
- A live permission prompt from a real CLI answered by a phone: only `approve()` is driven
  directly in tests. Verify with the fake CLI in a scratch instance.
- `GET /kill-switch` `by`/`via` after the tray's switch: set in `set_outbound_paused_all`,
  shown only through the API test path.

## 8. Gotchas found
- Python heredoc patches through Git Bash broke on `\0` in Rust source -> playbook rule 16:
  use the Edit tool or a script file for anything with a backslash.
- A test that derives its "allowed" list from the table under test can't catch a widened
  table (M24 survived until the list was written out) -> tests of a guard table use a fixed
  list from the design.
- After ws-redact, `events::clip` redacts before it cuts: anything that infers "was cut"
  must measure the redacted text.

## 9. Shared state left behind
Worktree `..\orch-072b2` (keep until slice 1 merges), scratch `%TEMP%\orch-scratch\072b2\`.
No processes, ports or instances.

## 2026-11-29: SUBMITTED slice 1 for review (hash in the report).

## 2026-11-29: slice-1 fixes SUBMITTED for diff-only re-review (api-072b2 d393c93..cdd75c1). Slice 2 handed off at code HEAD d243ebd (api-072b2-s2).

## 2026-11-29: third session handed off at code HEAD c187889 (api-072b2-s2). Next: revoked_client probe fix, tainted lists, response caps (after the 3 decisions), media, limits test.

## 2026-11-29: fourth session handed off at code HEAD 66fdc4a (api-072b2-s2). Next: response caps (plan in the fourth-session section), message text route, /state caps, too_large, media, limits test.

## 2026-11-29: fifth session handed off at code HEAD 2cbf8d5 (api-072b2-s2). Done: RESPONSE_CAP, max_bytes, message clip + text route. Next: /state and /snapshot caps, queue too_large, media, limits test.

## 2026-11-29: sixth session handed off at code HEAD c52ddc4 (api-072b2-s2). Done: /state Needs you isolation fix, /state and /snapshot caps, review-072s2a MED 1-3 and the instance.json LOW. Next: MED 4, the docs LOW, X7, queue too_large, media, limits test.

## 2026-11-29: seventh session: slice 2 COMPLETE at code HEAD 52abfb6 (api-072b2-s2). Done: MED 4, X7, the ClientProof docs LOW, queue too_large, media, no PC paths in v1 bodies, the limits-table test. Ready for review of 6ed2d85..52abfb6.

## 2026-11-29: eighth session: review-072b2-s2b MED 1-3 and LOW 1 fixed (1053fde, 04f27f6, eff1b16, 9119319). Handed off at code HEAD 9119319 at ~50% context. Next: LOW 2-5, then the re-review.
