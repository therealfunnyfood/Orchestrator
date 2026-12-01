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
