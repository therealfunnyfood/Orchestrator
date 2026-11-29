# Review log: guard

One log per area (see dev-playbook.md §2). Reviewers commit only this file. No names, no secrets.

## Log
Format: `- date | review id | short hashes (joined with +) | VERDICT | findings`
- 2026-11-29 | review-guard-1 | uncommitted (tools/guard, tools/hooks, tools/install-hooks.ps1 as of 09:52) | FIX-REQUIRED | HIGH relative script path in the settings snippet wedges every tool call when cwd isn't the repo root (README.md:281); HIGH H6 is self-serve-overridable (inline ORCH_GUARD_ALLOW=H6/ALL, agent-writable allow file) (orch_guard.py:117,275,300,317); 8 MED (redirect counts as read-only; env/~ path forms miss A2/W1; PowerShell kill forms miss G5; I1 blocks grep/commit messages and the guard's own test command; pre-push scans HEAD not the pushed refs; merging main into a branch trips the 30-file limit; --no-verify/hooksPath unguarded; hooks have no tests); 13 LOW. 72/72 guard tests pass; 11 of 12 guard mutations killed; hook mutation survives (no hook tests). Details below.

## Review details

### review-guard-1: uncommitted guard work: FIX-REQUIRED, 2 HIGH, 8 MED, 13 LOW
Fresh Opus review. Read: tools/guard/orch_guard.py, test_orch_guard.py, README.md; tools/hooks/{pre-commit,pre-push,
privacy-scan,reference-transaction}; tools/install-hooks.ps1. release.py skimmed only (header and lock code), not
reviewed. Everything ran in a throwaway clone under %TEMP% (guard files copied in; hooks installed into the clone's
.git/hooks only; a bare repo in %TEMP% as remote). Nothing installed in the real .git/hooks or .claude/. No windows,
no input, no cargo. Clone deleted after (7.1 MB), plus the 30 temp dirs this review's test runs leaked.

What ran:
- `python -I tools/guard/test_orch_guard.py` in the clone: **72/72 ok**.
- 213 extra probe cases (bypasses and false positives) against `evaluate()`: findings below.
- Hook flows with hooks installed in the clone: docs commit on main OK; src commit on main refused; src commit in a
  worktree OK; `git merge --ff-only <branch>` on main OK; `git push origin main` OK; `reset --hard HEAD~1` on main
  refused by the ref guard; `update-ref -d refs/heads/main` refused; `branch -D` of a worktree's branch refused (by
  git itself); `pack-refs --all` and `gc` OK; privacy hit in a docs commit refused.
- Mutations of orch_guard.py (each applied alone, then restored and `cmp`-checked): G1 off (5 fail), strip_quoted
  off (3), repo_kind never "shared" (5), H6 off (4), I2 off (4), override not per-rule (1), ff-only exemption off (1),
  W1 off (3), G4 unset-var check off (1), A2 off (2), is_read_only always False (4): **11 killed**. I1 script scan
  off: **survives** (no test). Hook mutation: ref guard's is-ancestor check replaced by `false` → `reset --hard
  HEAD~1` moved main back, and no test exists to catch it.

Findings:
```
HIGH tools/guard/README.md:281 — the settings snippet runs "tools/guard/orch_guard.py" relative to the hook's cwd (Claude Code runs hooks in the session's current dir). After any persisted `cd docs` (or a session started in a subfolder) python can't open the file and exits 2 (measured: python exits 2 on a missing script), which Claude Code treats as a block: every Bash/PowerShell/Write/Edit is denied, including the `cd ..` to recover. So the "fails open" claim is false for this case, and a session whose cwd is a worktree runs that worktree's (possibly edited) copy of the guard. — use "${CLAUDE_PROJECT_DIR}/tools/guard/orch_guard.py" in args (the hooks doc's own pattern), and say in the README that the guard runs from the main checkout.
HIGH tools/guard/orch_guard.py:117 (+:300, :317, :275) — H6 is documented (README, playbook §2) as needing the user's go, but allowed_rules() accepts an inline ORCH_GUARD_ALLOW=H6 or =ALL from the command itself (probe: `ORCH_GUARD_ALLOW=H6 sed -i ... tools/guard/orch_guard.py` passes), the block message tells the agent to do exactly that, and the allow file <common>/orch-guard-allow.json is not protected (probe: Write {"ALL": 9e12} to it passes; `echo ... > .git/orch-guard-allow.json` passes; `ORCH_GUARD_ALLOW=I1 python tools/guard/orch_guard.py allow H6 --why x` self-grants). One token disables every rule. — ignore H* and ALL in inline overrides; make ALL never include H6; add the allow file (and orch_guard.py allow …) to H6 for Write/Edit and shell; don't suggest ORCH_GUARD_ALLOW in the message for H rules.
MED  tools/guard/orch_guard.py:142 — is_read_only() ignores redirection, so a "read verb" that writes passes A1/A2/W1: `echo {} > /c/Users/x/AppData/Roaming/Orchestrator/settings.json` and `cat x > .../Programs/Orchestrator/a.dll` are allowed; `find <installed dir> -delete` too. — a segment with `>`, `>>`, `| tee`, `-delete`, `-exec` or `Out-File` is never read-only; add those three as test cases.
MED  tools/guard/orch_guard.py:172 (+:53, :164) — A2 misses `$LOCALAPPDATA/Orchestrator` (bash) and `${env:LOCALAPPDATA}\Orchestrator`; W1 misses `cd ~/agent-business`, `$HOME/agent-business`, `$env:USERPROFILE\agent-business` (the natural ways to name it) and a Write to `~/agent-business/x`. — one expand() helper used by A1/A2/W1/G4 that resolves ~, $HOME, $X, ${X}, $env:X, ${env:X}, %X% from os.environ before matching.
MED  tools/guard/orch_guard.py:174 — G5 misses the PowerShell forms in a PowerShell-first repo: `Stop-Process -ProcessName x` (the real parameter; -Name is its alias), `kill -Name x`, `spps -n x`, `gps x | Stop-Process`, plus `taskkill -im x` and `wmic process where name=... delete`. — match Stop-Process/spps/kill followed by -n/-name/-processname (any prefix), any `| *(Stop-Process|spps|kill)` pipe, taskkill [/-]im, wmic … delete.
MED  tools/guard/orch_guard.py:247 (+:250) — I1 scans the raw command, so normal work is blocked: `grep -rn SendInput src/`, `git log --grep=SendMessage`, `git commit -m "native_allow: reject SendInput"` (native_allow.rs is all about rejecting injected input). The script scan blocks the guard's own documented test command `python -I tools/guard/test_orch_guard.py` and `python tools/guard/orch_guard.py allow …` because those files contain the API names. — run I1 on strip_quoted() text, skip read-only segments, and skip the script scan for tools/guard/*; add the four as pass cases.
MED  tools/hooks/pre-push:4 — scans @{u}..HEAD (or HEAD --not --remotes), not the refs being pushed. Reproduced: from the main checkout `git push origin leak` (a branch whose commit had a hit, made with --no-verify) went through; from that branch's worktree it was refused. — read the stdin lines `<local ref> <local sha> <remote ref> <remote sha>` and scan `<remote sha>..<local sha>` (or `<local sha> --not --remotes` for a new ref); skip deletions.
MED  tools/hooks/pre-commit:33 — also installed as pre-merge-commit, where the staged names are everything the merge brings in. Reproduced: main gained 31 docs files, then `git merge main` in a worktree branch (the playbook's landing step) was refused and left a half-done merge. — skip the file-count check when MERGE_HEAD exists (`git rev-parse -q --verify MERGE_HEAD`).
MED  tools/guard/orch_guard.py:242 — `git commit --no-verify`, `git config core.hooksPath …` and `git -c core.hooksPath=… commit` aren't guarded: one flag drops the src-on-main check and the privacy scan (rule 1). Also not caught by H6: `python -c "open('tools/guard/…','w')"`, `perl -pi`, Write to ~/.claude/settings.json (user settings can remove the hook). — add --no-verify / core.hooksPath to G1 or H6; add the user settings path to H6.
MED  tools/hooks/ (all four) — no automated tests; a mutation of reference-transaction (is-ancestor → false) let main move back and nothing failed. Playbook §3: a surviving mutation is a finding. — add tools/hooks/test_hooks.sh that builds a temp clone + bare remote and asserts the flows listed above (incl. the two MED repros), and run it in the same mutation check.
LOW  tools/guard/orch_guard.py:188 — G1 misses `git add --update`, `-Av`, `./`, `:/` (the 30-file limit is the backstop). — match -[a-zA-Z]*[Au] bundles, --update, ./ and :/.
LOW  tools/guard/orch_guard.py:150 (+:145, :191) — G2 target is only the first cd/-C; misses `cd <wt> && … && cd <main> && git reset --hard`, `git -c k=v reset`, `git --no-pager stash`, `git.exe stash`, `bash -c 'git reset --hard'`, `--git-dir=`/`GIT_DIR=`, `git -C ~/…`; a `# merge --ff-only` comment exempts a non-ff merge. Note: when the ref guard refuses `reset --hard`, the index and files have already been reset (observed: staged reverse diff left behind), so the ref guard doesn't protect uncommitted work; only G2 does. — evaluate repo_kind per segment after the last cd; skip global git options; strip comments; say this in README.
LOW  tools/guard/orch_guard.py:176 — G3 misses `git push origin :main` (refspec delete) and bundled `-fu`. — match `\s:\S` and -[a-z]*f bundles.
LOW  tools/guard/orch_guard.py:212 — G4 misses `${HOME}`, `ri -r`/`Remove-Item -r` (abbreviated -Recurse), `find / -delete`, `rm -rf C:/Users/<x>` (only the backslash and /c/ forms are listed), `rm -rf D:/dev`; false positive on `rm -rf "$TEMP/x"` / `$TMPDIR/x` (set env vars counted as unset, though the playbook says to delete per-run scratch). — treat a var as unset only if not in the command and not in os.environ; accept -r abbreviations.
LOW  tools/guard/orch_guard.py:230 — A3 passes when ORCH_HOME appears anywhere (a comment, `ORCH_HOME= cargo run`); false positive on `cp target/release/orchestrator.exe dist/` (and any copy/sign of the exe). — require ORCH_HOME=<non-empty> as an assignment; treat cp/Copy-Item/signtool/Get-FileHash as non-launching.
LOW  tools/guard/orch_guard.py:164 — W1 is a prefix match: `D:/dev/Dockyard` is blocked; quoted text (`gh issue create --body "like D:/dev/Dock"`) is blocked; a session whose cwd already is D:\dev\Dock isn't checked. — match on a path boundary, use strip_quoted text, check cwd too.
LOW  tools/guard/orch_guard.py:119 — the override is read from anywhere in the raw command, incl. a -m message or echo (`git commit -m 'ORCH_GUARD_ALLOW=G1' && git add -A` passes). — read it from strip_quoted text, as an assignment prefix only.
LOW  tools/guard/orch_guard.py:63 — I2's name filter blocks real non-UI tests: `window_audit_lines_are_unchanged_and_by_is_enforced`, `ui_script_does_not_redeclare_the_ipc_global`, `tray_icon_with_dot`, `--features native`; misses `cargo t -- --ignored`, `cargo nextest --run-ignored`, a test exe run with --ignored, and ORCH_UI_TESTS=hidden in a comment/echo counts. — since UI tests are #[ignore], key on --ignored/--include-ignored/--run-ignored (any cargo alias or test exe) and narrow the name list to native_allow|allow_dialog.
LOW  tools/guard/orch_guard.py:242 — H6 false positive on `git diff tools/guard/ > /tmp/p.diff` (the target, not the source, is what matters). — check only the write target.
LOW  tools/guard/test_orch_guard.py:13 — each run leaks two temp dirs (OTHER and the worktree's parent); 30 were in %TEMP% from earlier runs; no test for the I1 script scan (mutation survived). — rmtree both in a finally; add a script-scan case.
LOW  tools/hooks/pre-commit:12 (+:21) — literal newlines inside the printf strings (works, but looks like a broken \n; write '%s\n'); `(^|/)\.env\..*` also refuses a `.env.example` template. — fix the printf; allow *.example.
LOW  tools/hooks/privacy-scan:11 — an added line whose text starts with "++ " shows as "+++ …" and is taken as a file header, so it's skipped. — only treat "+++ " as a header right after a "--- " line.
LOW  tools/hooks/privacy-scan:8 — the pattern matches the playbook's, but not the user's surname (not written here); consider adding it, built from pieces like the others.
```

Fail-open: acceptable for G/A/W/I (speed bumps, and a broken guard shouldn't stop all work), but (1) the
missing-script case is actually fail-closed and wedges the session (HIGH above); (2) write the crash to
orch-guard.log so a silently disabled guard is visible; (3) consider exit 2 on a crash only for Write/Edit/shell
calls that name tools/guard, .claude/settings or the allow file (the moment the guard itself is changed).

Also seen (not a code finding): the real repo's .git/hooks already holds an older pre-commit (without the
main-checkout src check) and no reference-transaction or pre-merge-commit. Reinstall after this lands.
"MultiEdit" in the matcher isn't a tool listed in the hooks doc (harmless).

Not reviewed / not run: release.py (only skimmed), release-check.ps1, the guard inside a live Claude Code session
(the HIGH path issue is from the hooks doc plus python's measured exit code, not a live run), install-hooks.ps1 on a
repo with core.hooksPath set, cargo anything.
