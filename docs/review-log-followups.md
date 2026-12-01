# Review log: followups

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
