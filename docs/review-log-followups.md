# Review log: followups

- 2026-12-01 | followups-pass (bookkeeping, see sections below) | 9e916a7+2acf52e | PASS-WITH-NITS | 9e916a7 PASS-WITH-NITS; its MED (release.py sums) fixed by 2acf52e, whose diff-only re-review is PASS-WITH-NITS. Does not cover e5c68ef or the merge bdcae20 (no review of their own).

## 2026-12-01: review of 9e916a7 (diff 884ade9..9e916a7), Opus 5.5 reviewer

**Verdict: PASS-WITH-NITS**

Evidence (run in the followups worktree, release.ps1 NOT run):
- `cargo build`: ok. `cargo build --release 2>&1 | grep -i warning`: no output.
- `cargo test -q`: 406 passed, 0 failed, 8 ignored.
- Mutations (all restored, `git diff --quiet` clean afterwards):
  - updates.rs `parse`: `split(['.', '-'])` -> `split('.')`: `version_order` FAILS (caught).
  - updates.rs `parse`: `unwrap_or(0)` -> `unwrap_or(u64::MAX)`: survives (expected; only non-numeric parts, not this test's scope).
  - events.rs:1046 drop the "not after a letter or digit" clause: restates_tests pass.
  - events.rs:1045 drop `cur.is_empty()` instead: restates_tests pass.
  - drop both: `a_range_is_two_numbers_not_a_negative` FAILS (caught).

Findings:
- **MED tools/guard/release.py:130-136**: the guarded release flow copies only the `.exe` out of the throwaway
  worktree's dist; the new `SHA256SUMS.txt` written by release.ps1:37 stays in the worktree and is deleted. Also
  `free_name` may rename the exe to `...-2.exe`, which would no longer match the name inside the sums file. So the
  release owner still has to make the sums file by hand. Fix: copy `SHA256SUMS.txt` alongside (or regenerate it from
  the copied exe, with the asset name it will be uploaded under). Not a regression; the feature just isn't wired
  into the official flow yet.
- **LOW src/events.rs:1046**: confirmed redundant. At a '-', `cur` is non-empty exactly when the previous char was
  alphanumeric (alphanumerics always extend `cur`; an accepted minus is always followed by a digit, never another
  '-'). Delete the `&& !(i > 0 && cs[i - 1].is_alphanumeric())` clause and reword the comment at 1038-1039 to
  "a '-' that starts a word and is followed by a digit stays attached". The mutation runs above show either guard
  alone is enough.
- **LOW src/updates.rs:78**: the test's `newer` re-implements `parse(a) > parse(b)` instead of calling the code
  `check()` uses (updates.rs:39 `parse(&tag) <= parse(VERSION)`). Fine today since it's the same `parse`, but a
  tiny `fn is_newer(tag, current)` used by both would make the test cover the real comparison.

Checked and OK:
- updates.rs semantics: `Vec<u64>` lexicographic order gives 0.7.2-4 > 0.7.2-3 > 0.7.2 > 0.7.1-1 and 0.7.10 > 0.7.9;
  `-N` is treated as a build revision after the base version (not semver pre-release), which is what this
  project's `0.7.2-4` tags mean. Leading `v` ignored both ways.
- release.ps1:36-37: runs after the installer is copied to `$out`; path from `$PSScriptRoot` (absolute), version
  from Cargo.toml, same name as `$out`. `[IO.File]::WriteAllText(path, string)` writes UTF-8 without BOM on both
  PowerShell 5.1 and 7; LF ending; two spaces. The updater's parser (updates.rs:59) splits on `` `n `` and `\s+`,
  matches it. `$ErrorActionPreference='Stop'` covers failures; nothing after it in the script.
- config.rs:328: only caller outside tests is main.rs:804-805, already under `#[cfg(debug_assertions)]`; release
  build has no warnings or errors.
- CHANGELOG.md:7 wording is clearer and correct.

## Re-review 2acf52e (diff efea421..2acf52e) — PASS-WITH-NITS

Reviewer: fresh Opus, diff-only.

- Prior MED (release.py sums) fixed: `write_sums` hashes the copied file and names its final (possibly `-2`) name; format
  `<lowercase sha256>  <name>\n`, binary write (LF, UTF-8/ASCII), overwrite — byte-identical in shape to release.ps1:36-37.
  dist/ is created first (`makedirs exist_ok`). Guard refusals unchanged (not-a-commit, not-on-main, lock, leftover wt,
  build failure, ≠1 installer all raise before copy/sums).
- Prior LOWs fixed: events.rs minus clause — removed part was redundant (an alnum before '-' means `cur` is non-empty);
  updates.rs tests now call the real `is_newer` used by `check()`.
- LOW tools/guard/test_release.py:87 — rename case reads sums with `read_text()` (universal newlines), so a CRLF regression
  is only caught by the first test's `read_bytes()`; use `read_bytes()` in both.
- LOW tools/guard/release.py:108 — in the `-2` case SHA256SUMS.txt is overwritten and lists only the newest installer; the
  older exe in dist/ loses its entry. Fine if "latest build only" is intended; say so in the docstring.

Ran: `python -I tools/guard/test_release.py` 10/10 OK; `cargo test -q` 406 passed, 8 ignored.
Mutations (all restored, `git status` clean): sums written with `\r\n` → test_success FAILS; hash worktree-named path
instead of copied `out` → 1 FAIL; `is_newer` `>` → `>=` → version_order FAILS.
