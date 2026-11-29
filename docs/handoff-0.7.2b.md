# Handoff: API 0.7.2b, the phone gaps (2026-11-29, builder 072b2)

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
