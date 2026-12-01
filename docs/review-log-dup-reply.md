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
