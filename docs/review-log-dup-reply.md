# Review log: dup-reply

## 0ac2faf "Fold a final reply that only restates the turn's tell_user" (Opus 5.5, fresh review)

**Verdict: FIX-REQUIRED** (one HIGH).

Ran: `cargo build` OK; `cargo test -q` 381 passed, 0 failed, 8 ignored; `node --check ui/app.js` OK.
UI not opened (read-only review of app.js/app.css).

### Findings

- **HIGH src/events.rs:1040 — the ≥80% distinct-word rule folds replies that carry new or opposite meaning.**
  Probed with a scratch test (not committed), all four returned `restates == true`:
  1. tell_user "Done with the first pass: all 3 builders are running, 2 of them passed tests and the third is
     still going. I will tell you when it is finished, about 10 minutes." vs reply "Done, all 3 passed." → folded
     (reply claims something the tell_user didn't say).
  2. tell_user "The release is not ready yet." vs reply "Release is ready." → folded (opposite meaning).
  3. same long tell_user vs reply = its first sentence + "I need you to approve the release." → folded (a new ask
     to the user is hidden behind "same as the message above").
  4. tell_user "3 passed, 2 failed." vs reply "2 passed, 3 failed." → folded.
  A bag of distinct words ignores order, negation, numbers and how many new words were added; the fold label
  actively tells the user not to look. Fix: drop the bag rule. Fold only when
  (a) the reply's word sequence is a contiguous run inside one tell_user (existing rule; keeps order, so
  "release is ready" is not a run of "release is not ready"), or
  (b) near-equal: word-level edit distance between the reply and one tell_user ≤ max(1, 10% of the longer one),
  with no inserted word in the reply that is a digit/number, "not"/"no"/"n't"-style negation, or ends a "?".
  Add tests for the four cases above (must stay unfolded) plus the existing positive cases (the
  `mostly_overlapping` example would need rewording or moving under (b)).
- **MED src/events.rs:154,164,298 — clearing/guard paths untested (mutation check).** Mutations tried:
  remove clear on `result` → test fails (good); bag rule → `false` → test fails (good);
  remove `!sub` on the text arm → all pass; remove `!sub` on the tool_use arm → all pass; remove clear in
  `turn_start` → all pass; remove clear in `turn_end` → all pass. Add a translate test with a `sub` text and a
  `sub` tell_user, and one that calls `turn_start`/`turn_end` (no `result` line) between tell_user and the reply.
- **LOW ui/app.js:875 — `e.onclick` toggles on any click inside the opened reply**, so clicking a link or
  thread link in it also folds it again. Toggle only from the fold line / when closed, or skip clicks on `a`.
- **LOW src/claude_projects.rs:393 — imported history goes through `translate` with no `result` lines**, so
  `told` spans every imported turn and an old reply can fold against an older turn's tell_user (only if the
  imported conversation used mcp__app__tell_user). State is cleared by the next `turn_start`, so no live leak.
- **LOW src/mcp.rs:382/713 — messages shown "like tell_user" through the other tool path aren't tracked**, so
  restatements of them aren't folded. False negative only; note, no fix needed.

### Checked, fine
- Races: `told` keyed per thread, all accesses under one mutex, no lock held across another lock
  (text arm takes `told` alone; tool arm takes `told` alone). Per-key test passes.
- XSS: fold label built with `h()` → `textContent`; reply HTML is the existing `md()` path, unchanged.
- Markup: `md()` wraps paragraphs in `<p>` (app.js:223) and every other block in an element, so
  `> :not(.fold)` hides the whole body; no bare text nodes.
- Prompt: the app.rs line is a static literal, no interpolation, so the prompt stays byte-stable.
- Dup/dead: none found; `words()` has no existing twin in src/.

## 5eb739c + merge 6d51bf1 — diff-only re-review of de94f50..6d51bf1 (Opus 5.5)

**Verdict: FIX-REQUIRED** (one HIGH).

Ran: `cargo build` OK; `cargo test -q` 384 passed, 0 failed, 8 ignored; `node --check ui/app.js` OK. UI not opened.
Merge: clean. `git merge-tree 5eb739c cef98ef` gives exactly the tree of 6d51bf1. `diff cef98ef..6d51bf1` touches only
dup-reply files. No conflict markers.

### Previous findings
- HIGH (80% bag rule): gone. The four listed cases are tests and stay unfolded (`replies_with_new_information_stay_unfolded`).
  But see the new HIGH below.
- MED (guards untested): fixed. Mutations, each run against `cargo test -q restates`:
  `!sub` text arm (304) FAIL; `!sub` tool arm (311) FAIL; turn_start clear (154) FAIL; turn_end clear (169) FAIL;
  forget_told no-op (164) FAIL; near-equal threshold → `if false` (1065) FAIL; risky reply side off (1079) FAIL;
  risky tell side off (1074) FAIL; `?` check off (1052) FAIL. **Survived:** threshold `1usize.max` → `3usize.max`
  (see LOW).
- LOW (UI toggle): fixed. `fold.onclick` only; links inside the opened reply no longer fold it.
- LOW (import): fixed. `forget_told` on each imported user message (claude_projects.rs:389). `to_events` is only
  called from `resume_past_session`, before the first turn_start, so it can't wipe a live turn.

### Findings
- **HIGH src/events.rs:1065 — near-equal counts a one-word substitution as 1 differing word, so short replies
  with the opposite meaning still fold.** Checked with a scratch test (not committed): "The deploy succeeded." vs
  tell_user "The deploy crashed." → folded; "Please approve the release." vs "Please reject the release." →
  folded. `longer - LCS` = 1 ≤ max(1, 0). The reply carries a word the tell_user never said, which is the same class
  as the previous HIGH. Fix: count differing words as `n + m - 2*LCS` (words off the common subsequence on both
  sides), keeping the max(1, 10% of longer) limit. A substitution is then 2, so short messages only allow one added
  or dropped word. The existing positive test (29 → 30 words, 1 added) still passes. Add the two cases above as tests.
- **LOW src/events.rs:1102-1123 — no boundary test for the 10% limit.** Mutating `1usize.max` → `3usize.max`
  passes every test. Add a just-over-the-limit case, e.g. 2 added words on a 10-word message, which must stay unfolded.
- **LOW src/events.rs:1049 — rule (a) folds a fragment that drops a negation or qualifier of the tell_user.**
  "All tests passed." inside "Not all tests passed." → folded; "Ready." inside "The release is not ready yet."
  → folded; "Tests pass on Linux." inside "...but break on Windows." → folded. No new information is hidden, and the
  full tell_user is visible above, so this follows the spec. Optional hardening: reject (a) when the tell_user word
  right before the run is `risky`.

### Checked, fine
- The traceback visits every non-LCS word on both sides, so `risky` covers inserted and dropped words. The
  `?` check runs before (b) only, as specified. DP is O(n·m) per tell_user; the inputs are short chat texts.
- CSS: `.fold` stays visible when open with a show/hide label; `cursor:pointer` moved to the fold line only.

## f563c37 re-review (diff-only, src/events.rs) — FIX-REQUIRED

Reviewer: fresh Opus, diff `f563c37~1..f563c37`. `cargo build` ok; `cargo test -q` 385 passed, 0 failed,
8 ignored; `node --check ui/app.js` ok.

### Previous findings
- HIGH (swap = 1 diff): fixed as specified. `n + m - 2*LCS` (events.rs:1092); LCS is an order-aware DP, not a
  bag of words. Short swaps ("deploy succeeded/crashed", "approve/reject") stay unfolded, tested.
- LOW (limit boundary): fixed. 20-word cases: 1 swap folds (2 diffs, at limit), 4 swaps stays unfolded.
- LOW (fragment drops a negation): fixed. Run must start the message or follow `. ! ? :` / newline, and the word
  before it must not be a negation (events.rs:1074-1076).

### Mutations run (each restored, `git status` clean after)
- one-sided count `longer - dp` → `replies_with_new_information_stay_unfolded` fails.
- drop `f[k]` sentence-start check → `a_fragment_folds_only_from_a_sentence_start` fails.
- drop the negation-before-run check → same test fails (line 1165).

### Scratch probes (temp test, removed)
"3 tests failed" vs "4 tests failed" → kept. Reordered "Frontend passed, backend failed" vs swapped → kept.
Short reply under a long tell_user ("Deploy done." vs 24 words) → kept (diff ≥ m−n). Then:

### Findings
- **MED src/events.rs:1092 — the 10% limit still lets one meaning-changing word swap fold once a message has
  ≥20 words.** Probed on a 24-word tell_user: replacing "succeeded"→"crashed" folds; "main"→"staging" folds. On a
  42-word message, swapping "frontend passed and backend" → "backend passed and frontend" (4 diffs, limit 4) folds.
  This matches the rule the last round asked for, so it is a spec gap, not a builder error, but it is exactly the
  false positive the feature must avoid, and the new test at :1155 asserts it as wanted. Proposed fix: rule (b)
  allows only added/dropped words, no substitutions: also require `dp[n][m] == n.min(m)` (one side is a
  subsequence of the other). Flip the :1155 assertion to `!restates` and keep a 1-added-word positive case.
  Orchestrator to confirm the rule change.
- **LOW src/events.rs:1081-1112 — an empty tell_user folds any one-word reply.** `restates("Blocked.", [""])` →
  true: n=1, m=0 → 1 diff ≤ max(1,0), traceback only checks `risky`. Fix: skip told entries with no words
  (`if t.is_empty() { return false; }`), add a test.
- **LOW src/events.rs:1033 — doc-comment line is ~150 chars; rewrap.**

## Re-review 6b1099b (diff 31aee37..6b1099b) — Opus 5.5, diff-only

**Verdict: PASS-WITH-NITS.** Rule (b) now matches the required spec and fails closed: reply must be a word
subsequence of one tell_user (greedy iterator check is correct; no usize underflow since n ≤ m after it), at most
max(1, m/10) dropped words, and no negation/digit word may occur fewer times in the reply than in the message.
Occurrence counting is alignment-independent: since w ⊆ t, `count(w,x) < count(t,x)` iff an occurrence of x was
dropped. Probed (temp test, removed): "not" twice in message, once in reply → kept; "7" twice, one dropped → kept;
"didn't" dropped → kept ("t"); "alpha alpha" vs "alpha bravo" → kept; wordless tell_user ("", "...") → kept;
case/punct "ALPHA, bravo!" vs "alpha bravo." → folds (intended). Previous MED and both LOWs are fixed.
cargo build OK; `cargo test -q restates` 11/11 pass; node --check ui/app.js OK.

Mutations (restates_tests only, restored, git status clean):
- M3 drop digit check → caught (near_equal_folds_only_when_the_reply_adds_nothing).
- M1 count comparison → presence (`!w.contains(x)`) → **survives**.
- M2 extra-word limit `1usize.max` → `2usize.max` → **survives**.
- M4 remove the trailing-"?" guard → **survives**.

### Findings
- **LOW src/events.rs:1090 — occurrence counting is untested.** M1 survives; add the repeated-"not" (or repeated
  number) case from the probe above so the property the builder claims is pinned.
- **LOW src/events.rs:1086 — limit boundary untested for short messages.** M2 survives: the only over-limit test
  drops 3 of 20 (limit 2). Add e.g. a 9-word message with 2 words dropped → kept.
- **LOW src/events.rs:1129 — the "question" test no longer reaches the "?" guard** (reply adds "ok", so the
  subsequence check rejects it first); M4 survives. Use a reply that is a strict subsequence and ends in "?".
- **LOW src/events.rs:1039 (pre-existing normalisation)** — `words()` drops "-", so "Balance is 5 now." folds
  under "Balance is -5 now." Different values become equal. Rare; optional: keep a leading '-' on digit words,
  or treat a '-' directly before a digit as part of the word.
Not blocking: the fold logic is correct and fail-closed; the LOWs are test gaps plus one rare normalisation case.

## 2026-12-01: release review 0.7.2-4, f9d2f4c (Opus 5.5, fresh reviewer): PASS-WITH-NITS

- 2026-12-01 | release-review 0.7.2-4 | f9d2f4c | PASS-WITH-NITS | One tokenizer for words and sentence starts; a '-' before a digit (not after a letter/digit) stays on the number, so "5" no longer folds under "-5". New tests: copy counting of "not", 1-of-6 vs 2-of-6 short limit, "?" guard now reachable.
- 2026-12-01 | release-bookkeeping 0.7.2-4 | 0ac2faf+5eb739c+6d51bf1+f563c37+6b1099b | PASS | Manual line for the dup-reply chain: 0ac2faf, 5eb739c and f563c37 FIX-REQUIRED, fixed by 6b1099b (re-review PASS-WITH-NITS, 6872eb1). 6d51bf1 (merge main) has no conflict hunks.

Mutations on f9d2f4c (each restored, `git status` clean after):
- M1 minus handling off (`|| (minus && false)`): `a_minus_sign_stays_with_its_number` fails. Caught.
- M2 "?" guard off (`if false && ...`): `replies_with_new_information_stay_unfolded` fails. Caught.
- M3 drop the "not after a letter/digit" part of the minus rule: all tests pass. Survives.
Nits:
- LOW src/events.rs:1046 — M3 survives: no test has a digit-hyphen-digit like "3-5". Fail-closed (the mutant only folds less), so harmless; optional test `restates("range 3 5", ["range 3-5"])`.
