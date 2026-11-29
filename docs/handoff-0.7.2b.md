# Handoff: API 0.7.2b slice 2 (2026-11-29, builder 072b2, second session)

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
              atlas-handoff (chat_op table, errors), this file.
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
| Slice 2: chat_intent_only (on by default for "Phone through Atlas", test it) + ClientProof<Chat> | L0 | security: Opus high; the flag is set at pairing, and pairing code is frozen until the QR slice: ask the orchestrator how to set the default without touching pairing |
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
docs:         api-design.md (0.7.2b, §1.6), atlas-handoff.md (§4, §6), api-vectors.json, this file.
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
