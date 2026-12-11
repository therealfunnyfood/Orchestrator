# Fix plan: harness-audit H1, H2 and H5 (plan only, for docs/plan-harness-fixes.md)

**TL;DR:** All three findings are real. For each conversation, record the backend (H1), the system prompt (H2) and the model (H5) once, and keep them until that conversation ends. Later changes reach the model as a message block. The changes are medium-sized and touch billing routing, but not auth or crypto. Build them in one worktree after the audit-fixes branch merges, because both touch `src/app.rs`. Likely-to-worst: **3.5–6.5 h**.

## H1 HIGH: plan/API backend chosen again on every turn
- **Root cause:** `resolve_backend` (`src/app.rs:2910-2927`) re-balances the mix on every turn. Orchestrator turns call it at `:2073` and threads at `:4764-4765` (`thread_backend_for`). A resumed conversation can switch between the subscription and the API key, so the prefix is paid again and Opus 5.5 thinking blocks are dropped. The usage-limit fallback in `src/runner.rs:949-958` also resumes the same conversation on `api`.
- **Fix:**
  1. `src/store.rs:16-53` (`ThreadRow`) and `:117-124` (`OrchRow`): add `pub session_backend: String` (serde default `""`).
  2. `src/app.rs`: add `fn sticky_backend(&self, ws, stored: &str, resume: Option<&str>) -> String`.
     - Mix 0, mix 10 or an empty API key: return `resolve_backend(ws)` straight away. These are clear user intent.
     - Otherwise, when `resume` is set and `stored` is non-empty: return `stored`.
     - Otherwise: return `resolve_backend(ws)`.
  3. Use it at `:2073` and `:4765`.
  4. Where each turn's result is saved (`:1678` for threads, about `:2158-2170` for the orchestrator): write `session_backend`. If the backend was `auto` and `backend_used == "api"` (the fallback ran), write `"api"` so the conversation doesn't switch back.
  5. `finish_handoff` `:1340-1352` and `reset_orchestrator` `:2000-2004`: clear the field.
  6. Mix text in `orchestrator_head` `:2966-2969`: change "routes every turn" to "picks each new session's backend". **This overlaps audit-fixes (prompt constants): leave this edit to that thread, or apply it after their merge.**
- **What the user sees:** the mix now evens out across conversations instead of turns, so a long thread stays on one side. A changed mix applies from the next new conversation. Business workspaces are unchanged (always plan).
- **Tests (in `src/app/cache_tests.rs`):** write this failing repro first: at mix 5, alternate the usage split between turns. Today `resolve_backend` flips between api and auto. After the fix, the resumed conversation keeps its backend.
  - A handoff picks the backend again.
  - After an auto→api fallback the conversation stays on api.
  - Mix 0 and an empty key override the stored value.
  - Update the existing tests at `src/app.rs:7697` and `:7705` only if their meaning is unchanged. Weakening them is not allowed.

## H2 HIGH: system prompt changes mid-conversation
- **Root cause:** `src/runner.rs:439-445` passes `--system-prompt-snapshot off`, so every resume sends the prompt as built at that moment.
  - Threads rebuild `worker_prompt` from the live project rules each turn (`src/app.rs:3193-3215`).
  - The orchestrator's frozen notes (`session_notes`, `:422`, `:2946-2958`) live only in memory, so after an app restart `known` is `None` and today's notes go into the prompt (`:2949-2952`).
  - `orchestrator_head` (the settings text) is never frozen (`:2944-2945`, `:2957`).
- **Fix (keep the flag off; the app stays in charge and the fake CLI can test it):**
  1. Persist `SessionNotes` (`:4340-4343`): store `notes_frozen`, `notes_seen` and `head_frozen: String` on `OrchRow`. Load them into the map when the app starts, and save them at `:2158`. `forget_session` (`:1992-1995`) also clears the stored copy.
  2. `prompt_for_turn` `:2946-2958`: when resuming, use the frozen head plus the frozen notes. If the current head differs from the frozen one, add a `[settings updated]` block, built the same way as `notes_update_block`.
  3. Threads: add `prompt_frozen` and `rules_seen` to `ThreadRow`.
     - `thread_prompt` `:3193-3203` returns `prompt_frozen` when the conversation is being resumed and the field is set.
     - A change in the rules is delivered once as a `[rules updated]` block in the turn message, around `:1545`.
     - `finish_handoff` clears both fields.
- **What the user sees:** a rules or settings change reaches a running conversation as a message instead of a new system prompt. A new role text from an app upgrade applies at the next handoff.
- **Tests:**
  - Failing repro first: build `App`, run a turn with `s1`, drop and rebuild `App` (restart), change the notes, resume `s1`. The system prompt must be byte-identical and a `[notes updated]` block must be sent. Today this fails at `:2949`.
  - Thread: change the rules between turns. The prompt stays the same and the block is sent once.
  - Mutation check: the tests must fail with the persistence removed.

## H5 MED: changing a thread's model keeps the same conversation
- **Root cause:** `configure_thread` (`src/app.rs:900-945`) writes `row.model` and `row.effort`. The next turn resumes the same conversation with the new `--model` (`src/runner.rs:420-434`).
- **Fix:**
  1. In `configure_thread`, when the model actually changes and `row.session_id.is_some()`: store it in a new `ThreadRow.next_model` field and queue `handoff_as(name, false)`. The handoff turn then runs on the old model.
  2. `finish_handoff` `:1348-1352` applies `next_model` and clears it.
  3. Effort changes still apply in place. A handoff turn costs more than one cache write.
  4. The tool description is prompt-audit #8 in `src/mcp.rs`. **That belongs to audit-fixes; don't edit it here.**
- **What the user sees:** after a model change, one handoff turn runs and the thread then continues in a new conversation on the new model. A thread with no conversation yet switches at once.
- **Tests:** failing repro first: after `configure_thread(model)` on a thread with a conversation, the next turn's spec must not be a resume on the new model. Also: no handoff when the model is the same, and an immediate switch when there is no conversation. Out of scope: the orchestrator's app-wide `orch_model` has the same problem (follow-up).

## Overlap with audit-fixes (branch audit-fixes)
- H1's mix text in `src/app.rs` and H5's description in `src/mcp.rs` are their files. Hand both edits over, or apply them after their merge.
- Every other change also touches `src/app.rs` (different hunks). **Start this work from main after audit-fixes merges**, never in parallel with it on `app.rs`.
- `src/store.rs`, `src/runner.rs`, `src/app/cache_tests.rs` and `src/events.rs` are not touched by H1, H2 or H5.

## Gates and estimate (medium risk: billing routing and persisted state)
| Step | Best | Likely | Worst |
|---|---|---|---|
| Builder: H1 (repro, fix, tests) | 30 | 50 | 80 |
| Builder: H2 (repro, persistence, thread freeze) | 45 | 75 | 120 |
| Builder: H5 (repro, next_model, handoff) | 20 | 30 | 50 |
| `cargo test -q` and clippy, once at the end | 10 | 15 | 25 |
| Fresh Opus-medium review of all 3, plus mutation check | 20 | 30 | 45 |
| Fix commits and a diff-only re-review | 0 | 15 | 40 |
| Live end-to-end test (debug exe, scratch ORCH_HOME, fake CLI, restart in the middle) | 15 | 20 | 35 |
| release.py and review log | 10 | 15 | 25 |
| **Total** | **2.5 h** | **~3.5 h** | **~6.5 h** |

**Rough usage:** about 2–4M tokens, roughly 10–20% of one 5-hour plan window. This is an estimate, not a measurement.

**Stop and report if:** the store has no load hook at startup for `session_notes`; `TurnResult` doesn't reach the place where the orchestrator's result is saved; or `handoff_as` can't run while a model change is pending.

I read the code around every line cited above. I didn't run anything (read-only review). No files were changed.
