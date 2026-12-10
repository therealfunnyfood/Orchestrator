# imgview 0.8.2 S1 notes (worktree orch-hk-082, branch hotfix-082 from v0.8.1)

## Ports (git cherry-pick -x, no conflicts; ui/app.js and ui/pipe_review.js auto-merged)
| original | port |
|---|---|
| 32c69d2 | c73d2ba |
| 1e1fd77 | 234a54d |
| a886148 | 68647e6 |
| 72796e7 | a75c912 |

Release commit: c8b123c "Release 0.8.2: version bump and changelog" (Cargo.toml, installer/Cargo.toml, Cargo.lock, installer/Cargo.lock, CHANGELOG.md).

## range-diff e4ade03..4f7adab v0.8.1..HEAD
Ports show `!` only because of the added "(cherry picked from ...)" trailer. a886148 also differs in one context line in
ui/app.js renderBrief (`box.append` vs `page.append`, a context line). The 3 review-log commits per range are shown as
dropped (`<`), as expected. No code hunk differs.

## Checks
- `node --check` ui/app.js, pipe_review.js, pipe_sheet.js, pipe_compare.js: all ok.
- `node ui/test/imgview.test.js`: all passed.
- `cargo build`: ok (no other cargo/rustc running beforehand). target\debug\orchestrator.exe kept for S2c.
- `cargo test -q`: run 1: 1211 passed, 1 failed, 29 ignored. The failure was
  `config::atomic_tests::a_reader_in_a_loop_never_sees_half_a_file` ("read 213: file not found", Windows rename race
  under parallel load; src/config.rs is untouched by this branch). It passed 3/3 alone. Full re-run: 1212 passed,
  0 failed, 29 ignored (+5 and +6 in the other test binaries). `cargo test -q pipe_sheet`: 6 passed.
- `cargo clippy -q`: exit 0, 27 warnings, all in files this branch does not touch in a lint-relevant way
  (result_large_err in web.rs, too_many_arguments, etc.). No errors.
- `tools/release-check.ps1 -ReportOnly`: 4 ports NOT REVIEWED (expected until S2 logs them), release commit recognised, exit 0.
