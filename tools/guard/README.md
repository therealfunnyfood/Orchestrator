# tools/guard: the guarded release

Only the release tool lives here. The git hooks are in `tools/hooks/` (install with `tools/install-hooks.ps1`), and the
Claude Code command hook is a proposal in `docs/guard-proposal/` until the user installs it.

```
python tools/guard/release.py status
python tools/guard/release.py build --sha <commit on main> --owner <id> [--report-only]
python tools/guard/release.py unlock --owner <id> [--stale]
```

`build` holds one lock (`<git common dir>/orch-release.lock`; a second release is refused), refuses a commit that is not
on `main`, builds a throwaway detached worktree of exactly that commit under Temp (so unreviewed edits on top cannot
ship), and runs `release.ps1` there **without** `-SkipReviewCheck`, so `tools/release-check.ps1` must pass first (every
commit since the last `v*` tag has a PASS or PASS-WITH-NITS line in `docs/review-log-*.md`, then `cargo test` on a clean
export). All or nothing: the installer is copied to `dist/` only after the build succeeds, under a name that does not
exist yet (`-2`, `-3`); on any failure nothing is copied and the lock and worktree are removed. It never installs,
launches, tags or pushes.

`--owner` is a self-declared label, not an identity: the lock stops an honest second release by accident, but anyone can
pass someone else's name (to `build` or `unlock`). Like the other guards it is a speed bump, not a security boundary.

Tests: `python -I tools/guard/test_release.py` (a fake build script in a throwaway repo, plus the real
`release.ps1`/`release-check.ps1` refusing an unreviewed commit). Not covered: a real `cargo build` of the app and
installer (the fake build script stands in).
