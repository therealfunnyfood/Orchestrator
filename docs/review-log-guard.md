# Review log: guard

One log per area (see dev-playbook.md §2). Reviewers commit only this file. No names, no secrets.

## Log
Format: `- date | review id | short hashes (joined with +) | VERDICT | findings`
- 2026-11-29 | review-guard-1 | uncommitted (tools/guard, tools/hooks, tools/install-hooks.ps1 as of 09:52) | FIX-REQUIRED | HIGH relative script path in the settings snippet wedges every tool call when cwd isn't the repo root (README.md:281); HIGH H6 is self-serve-overridable (inline ORCH_GUARD_ALLOW=H6/ALL, agent-writable allow file) (orch_guard.py:117,275,300,317); 8 MED (redirect counts as read-only; env/~ path forms miss A2/W1; PowerShell kill forms miss G5; I1 blocks grep/commit messages and the guard's own test command; pre-push scans HEAD not the pushed refs; merging main into a branch trips the 30-file limit; --no-verify/hooksPath unguarded; hooks have no tests); 13 LOW. 72/72 guard tests pass; 11 of 12 guard mutations killed; hook mutation survives (no hook tests). Details below.
- 2026-11-29 | review-guard-1-rr1 | 45c6ccf | FIX-REQUIRED | diff-only re-review of the review-guard-1 findings. Both HIGH closed (path re-scoped: the hook is now an uninstalled proposal and its README uses ${CLAUDE_PROJECT_DIR}; inline H/ALL overrides are refused). 7 of 8 earlier MED closed; the allow-file one is only partly closed. 4 MED open, all in docs/guard-proposal/orch_guard.py (not installed): allow file still writable with python -c/[IO.File] (:316,:423); S4 lets a kill by name through whenever ORCH_HOME/target\debug appears anywhere (:93,:430); S2/H4 miss work after a cd into a protected folder or app data (:389); S6 misses WScript .SendKeys( (:82). tools/hooks + install-hooks.ps1: no HIGH/MED left. 7 LOW. Tests: guard 181/181, hooks 32/32; mutations 7/7 guard + 3/3 hooks killed. release.py/test_release.py not reviewed. Details below.
- 2026-11-29 | review-guard-1-rr2 | c04a53e | FIX-REQUIRED | diff-only (merge-base 80b10b2..c04a53e) re-review of rr1. All 4 MED and all 7 LOW from rr1 closed. 2 new MED: the new "python -c with no write call is a read" exception (and the WRITE_HINT gate in _names_guard) lets os.system/subprocess/os.makedirs/os.rmdir/runpy/sqlite3/an imported module act inside a protected folder or the app data dir, and write the allow file or .git/hooks (orch_guard.py:424,:356,:96); the user's surname is now committed in pieces in privacy-scan:8 and test_hooks.py (rr1's own LOW suggested pieces, which was wrong: the playbook keeps the pattern out of the repo). 3 LOW. Tests: guard 214/214, hooks 33/33, release 7/7; mutations 5/5 guard + 2/2 release killed.
- 2026-11-29 | review-release-1 | 45c6ccf (tools/guard/release.py, test_release.py) | FIX-REQUIRED | HIGH release.py:102 sets CARGO_TARGET_DIR to %TEMP%\orch-release-target, but the installer embeds ../../target/release/orchestrator.exe (installer/src/main.rs:12) and release.ps1:34 copies installer\target\release\orchestrator-setup.exe, so a real build can't succeed (found by reading; no cargo run). The fake build script hides it. 4 LOW. With rr1 and rr2, all of 45c6ccf has now been reviewed; it still needs a PASS line after the fixes.
- 2026-11-29 | review-guard-1-rr3 | 777d039 (guard-proposal, tools/hooks) | FIX-REQUIRED | diff-only (main...777d039) re-review of rr2. Surname MED closed (0 hits in `git log -p main..guard-fix2`). python -c MED partly closed. 2 new MED: the "python -c is a read" exception fires on any ` -c ` in a segment starting with "py", so `python <any script> -c x`, `python -m pytest -c x`, `pytest -c …` and `pyinstaller -c …` run in a protected folder (orch_guard.py:451); one bad regex line in the new privacy-words.txt makes awk exit 2 with no output, and pre-commit/pre-push take that as clean, so the whole privacy scan is off (privacy-scan:12, pre-commit:47, pre-push:15). 6 LOW. Tests: guard 236/236, hooks 33/33, release 10/10; mutations 8/8 killed. Third fix round: simplify instead of patching (see details).
- 2026-11-29 | review-release-1-rr1 | 45c6ccf+777d039 (tools/guard/release.py, test_release.py) | PASS | HIGH CARGO_TARGET_DIR closed (the override is dropped, an inherited one is stripped too, and a test checks the real release.ps1 and installer paths); all 4 LOW closed. No real cargo build was run.
- 2026-11-29 | review-guard-1-rr4 | 9408274 (diff-only 777d039..9408274) | PASS-WITH-NITS | both rr3 MED and all 6 LOW closed: no interpreter exception in protected places (fail closed); the hooks refuse when privacy-scan exits >1; words are plain case-insensitive text, BOM/CRLF stripped, UTF-16 refused; -Ic / -c"…" are H6; S4 exempts only the exact whole-command form; the test temp dir is really removed; the trailer is the Opus line. 2 LOW nits. Tests: guard 257/257, hooks 38/38, release 10/10; mutations 7/7 killed. 0 hits for the surname pieces in `git log -p main..9408274`.
- 2026-11-29 | guard-land | 45c6ccf+777d039+9408274 | PASS | the guard work as a whole may land: 45c6ccf (review-guard-1, rr1, rr2; release tool via review-release-1 and its rr1), 777d039 (rr3), 9408274 (rr4). No HIGH or MED is open. The command hook stays an uninstalled proposal.
- 2026-11-29 | rebase-match-guard (bookkeeping) | 20409f8+190fe7f (landed on main; = reviewed 777d039+9408274, on top of 45c6ccf) | PASS | carries over guard-land: `git range-diff X^! Y^!` gives `=` for 20409f8 vs 777d039 and 190fe7f vs 9408274, and `git patch-id --verbatim` matches for both. No new review.
- 2026-11-29 | guard-install-1 (fresh review, on main) | 8c5bd31 | PASS-WITH-NITS | .claude/settings.json only: one PreToolUse entry with matcher `Bash|PowerShell|Write|Edit|NotebookEdit`. Per the Claude Code hooks docs, a matcher of letters and `|` only is a list of exact names (unanchored regex applies only with other characters), so `Edit` does not pull in other tools. Exec form (`command` python + `args`, no shell), `${CLAUDE_PROJECT_DIR}` substituted in each `args` element, `-I -S`, timeout 30 s. No permissions, env or other hooks. `python` resolves to a real python.exe (3.12), as exec form needs on Windows. Live: the installed hook blocked my own Bash probe that named the guard script (H6), so it fires and the path resolves. Same snippet as the reviewed README apart from the script path. 3 LOW, see Review details. NOT checked: that the user gave the go for the install (H6), or a full guard test run (H6 blocks it from this thread; the script is the reviewed 9408274).

## Review details

### guard-install-1 (8c5bd31): PASS-WITH-NITS, 0 HIGH, 0 MED, 3 LOW
LOW  .claude/settings.json:7 — the live guard runs from docs/guard-proposal/, and docs/ is where the commit guard allows main commits and the release check skips review as docs-only — do the planned move to tools/guard/ and point the hook there.
LOW  docs/guard-proposal/README.md:1 (and the dev-playbook §2 guard table) — still say "proposal, not installed" — update both to say it is installed and where.
LOW  .claude/settings.json:6 — the Monitor tool also runs shell commands and is not matched, so S/H rules can be skipped through it — decide whether to add `Monitor` (it is still an exact name, nothing broader).


### review-guard-1-rr4 (9408274, diff-only): PASS-WITH-NITS, 0 HIGH, 0 MED, 2 LOW
Fresh-context continuation by the rr3 reviewer (2 reviews done). I reviewed `git diff 777d039..9408274` (one commit on top of
777d039): orch_guard.py and its table, privacy-scan, pre-commit, pre-push, test_hooks.py, install-hooks.ps1 and the two READMEs.
Everything ran in a throwaway clone at 9408274 under %TEMP%, and nothing was installed. The clone (22 MB) was deleted
afterwards. My runs left no orchguard-* dir behind (0 before, 0 after).

What ran:
- `test_orch_guard.py` **257/257 ok**, `test_hooks.py` **38 OK** (67 s), `test_release.py` **10 OK**.
- 24 guard probes: every rr3 S2 miss now blocks (`python <script> -c`, `python -m pytest -c`, a non-literal open mode). These
  H6 forms block: `-Sc`, `-IS -c`, `-c'…'`, `perl -e"…"`, `pwsh -Command`/`-NoProfile -c`. The three test suites still
  pass. S4: the exact form and the `gps` form pass. A second kill on a new line, a backtick continuation, `&& taskkill`,
  -notlike and `orchestrator,claude` all block. `cat` in a protected folder still passes.
- 9 privacy-words cases, all as expected: an empty file, blank lines and comments; `zorb[` matched literally; BOM+CRLF;
  internal spaces; a backslash; padding; and `*` (matches nothing).
- Mutations, each applied alone and restored (`git status` clean), all **killed**: pre-commit ignoring the scan's exit
  code (2 fail), pre-push ignoring it (1), extra words as a regex again (1), the BOM not stripped (1), S4 exact form via
  match() rather than fullmatch() (5), INLINE_FLAG back to the spaced -c only (2), python exempt in protected places again (18).

rr3 findings:
- MED read exception (orch_guard.py:451): **closed** by dropping it. Any non-read in a protected place is blocked. The
  transcripts `python -I -c` replay pass-case is now H4, which is the intended fail-closed trade-off.
- MED scan errors fail open: **closed**. Both hooks refuse on rc>1 (tests for a crashing scan and for a UTF-16 file on
  commit and push), and words match as plain text.
- LOW case/BOM/UTF-16 and -Check: **closed** (tolower, BOM/\r stripped, UTF-16 refused with exit 2, `-Check` prints a NOTE).
- LOW -Ic / -c"…": **closed**. LOW S4 denylist: **closed** (an allow-list of the whole command). LOW open mode: **closed**
  (by the MED fix). LOW test temp dir: **closed** (the chmod retry, and a leftover now counts as a failure). LOW trailer: **closed**.
- Nit from rr3: tools/guard/README.md now says --owner is a speed bump. **Closed.**

```
LOW  docs/guard-proposal/orch_guard.py:462 — the exempt kill with a trailing comment (`… | Stop-Process # note`) is S4, because fullmatch runs on the raw command. It fails closed. — fullmatch on strip_comments(cmd).
LOW  docs/guard-proposal/orch_guard.py:463 — the S4 message still says "filter on our own test instance's path", but only one exact text passes now (the older `? { $_.Path -like '*claude-orchestrator\target*' } | Stop-Process -Force` form is now blocked). — quote the exact allowed command in the message.
```

Not reviewed / not run: a real cargo build; replay.py; the proposal in a live Claude Code session; install-hooks.ps1
without -Check (only through the suite).

### review-guard-1-rr3 (777d039): FIX-REQUIRED, 0 HIGH, 2 MED, 6 LOW. release tool: PASS
Fresh Opus diff-only review of `git diff main...777d039` (merge-base 32bc9cd, one commit). 777d039 is a squash of
c04a53e plus the fixes, built on main. c04a53e is on no branch, so the surname never reached main's history.
Everything ran in a throwaway clone at 777d039 under %TEMP%, and nothing was installed. The clone (21 MB) was deleted
afterwards, along with the 5 orchguard-* dirs that my runs leaked (see LOW). 11 older orchguard-* dirs from before this
review were left alone.

What ran:
- `test_orch_guard.py` **236/236 ok**, `test_hooks.py` **33 OK** (58 s), `test_release.py` **10 OK**.
- 72 probes against `evaluate()`, covering the brief's list (aliases, getattr, importlib, eval, compile,
  pathlib write_text/touch, io.open, -m, py -c, python3 -c, pwsh -c, powershell -Command) and more. The misses are below.
  Blocked as they should be: `import os as o`, `from os import system as s`, getattr, importlib, eval, exec/compile,
  pathlib, io.open, `python -m http.server`/`pip`, py/python3/pwsh/powershell -c, and code kept in a shell variable
  (`python -c "$c"`). Reads pass: `print(open('README.md').read())`, json.load, collections. H6 inline: python, python3,
  `py -3`, `-I -S -c`, perl -e, ruby -e, node -e, pwsh -c/-Command, powershell -c, `python -m shutil`, cmd /c, bash -c and sh -c
  are all blocked.
- Privacy words file: LF, CRLF and a missing final newline match. Uppercase, a UTF-8 BOM, UTF-16 and a bad regex don't (findings below).
- Mutations, each applied alone and restored (`git status` clean after), all **killed**: inline_code_is_read
  always True (9 fail), _names_guard back to the WRITE_HINT gate for -c (3), S4 strip without the -or/-not check (2),
  --follow-tags refused again (1); release.py keeping CARGO_TARGET_DIR (1), removing a worktree it didn't create (1),
  lock_age without the ValueError catch (1); privacy-scan without the extra-words line (1, in the full hook suite).
- Surname: `git log -p main..guard-fix2 | grep -ic` with both pieces from 32bc9cd gives 0. The commit message is clean too.

rr2 findings:
- MED python -c / WRITE_HINT: **partly closed**. Every rr2 probe now blocks (os.system, subprocess, makedirs, rmdir, runpy,
  sqlite3, `import coord`, `__import__`, and in H6 os.system/subprocess on .git/hooks and the allow file). The
  read case passes. New MED and two LOW below.
- MED surname in privacy-scan/test_hooks: **closed** (gone from both, with 0 hits on the branch). The replacement
  words file brings a new MED and a LOW below. The real repo has no `.git/privacy-words.txt` yet, so until the user creates it,
  the hooks don't scan for the surname (only the HANDOFF.md manual scan does).
- LOW S4 operator: **closed** for -notlike, -or, -not, -and and -ne. A LOW remains below.
- LOW --follow-tags: **closed**. `origin main` passes; --force, `origin main:other` and `origin task` are refused. A bare
  `git push --follow-tags` passes, just like a plain `git push`.
- LOW playbook pointer: **closed** (the §2 table row and the line below it).
- release HIGH CARGO_TARGET_DIR: **closed**. The env strips CARGO_TARGET_DIR and CARGO_BUILD_TARGET_DIR, and the repo has no
  .cargo/config. The new test asserts the paths in the real release.ps1 and installer/src/main.rs, and checks that an inherited
  override doesn't reach the build (its mutation was killed). Not run: a real cargo build.
- release LOWs: worktree removal **closed** (`created` flag plus a test); garbled "since" **closed** (falls back to the mtime,
  with a test); --owner as a speed bump **closed** (said in release.py's docstring, not in tools/guard/README.md, which threads
  read: nit); fixed target dir **moot**.

```
MED  docs/guard-proposal/orch_guard.py:451 — the read exception checks for `\s-c\s` anywhere in a segment whose first word merely starts with "py", then scans the whole segment as if it were code. So scripts and other tools with a -c argument count as reads in protected places. These pass S2: `cd /d/dev/OtherProj && python tools/sync.py -c x`, `… && python tools/coord2.py claim -c x`, `… && python -m pytest -c x`, `… && pytest -c pytest.ini`, `… && pyinstaller -c main.py`, `cd ~/other-ws && python run.py -c prod`, and with a session cwd of D:\dev\OtherProj, `python tools/sync.py -c x`. `python tools/coord.py claim -c x` is blocked only because CODE_ACTS has the word `coord` in it (a one-off patch). — This is fix round 3, so follow the three-round rule: drop the exception, so anything that isn't read-only in a protected place is blocked (fail-closed; reading a protected folder with cat/grep/git log still works). If it has to stay: the first word must be exactly python/python3/py/pythonw, only interpreter flags (-I/-S/-E/-B/-3 …) may come before -c, never -m or a script; and remove `coord` from CODE_ACTS.
MED  tools/hooks/privacy-scan:12 (+ pre-commit:47, pre-push:15) — each line of privacy-words.txt is spliced into the awk regex. A line that isn't a valid regex (e.g. `zorb(` or an unbalanced `[`) makes awk exit 2 with nothing on stdout. Both hooks only check whether stdout is empty, so the commit or push goes through with the whole scan off, built-in words included. Measured: with `zorb(` in the file, an added line containing the built-in email-domain word prints nothing (exit 2). — have the hooks refuse when privacy-scan exits with anything but 0 or 1. Match the extra words as literal strings (`index(tolower(t), tolower(w))`), with \r and a BOM stripped.
LOW  tools/hooks/privacy-scan:12 — an extra word with any uppercase never matches (the line is lowercased, the word isn't; measured). A UTF-8 BOM (Windows PowerShell's `-Encoding utf8`) makes the first word miss, and a UTF-16 file (5.1's Out-File default) matches nothing. Every one of these fails silently. install-hooks.ps1 -Check doesn't report a missing file (rr2 asked for this). — tolower(w) and strip the BOM; -Check warns when the file is missing or isn't ASCII/UTF-8; say in the README how to write it.
LOW  docs/guard-proposal/orch_guard.py:100 (INLINE_FLAG, used at :384) — bundled and no-space forms skip the "inline code naming a guard path is H6" rule and fall back to the WRITE_HINT gate: `python -Ic "import os; os.system('rm .git/hooks/pre-commit')"` and `python -c"import os; os.system('rm .git/hooks/pre-commit')"` pass H6 (S2 fails closed for them). — match `\s-[A-Za-z]*[ce](\s|["'])` plus -command, or drop the WRITE_HINT gate for any interpreter segment with inline code.
LOW  docs/guard-proposal/orch_guard.py:369 (_own_kill_strip) — the operator check is a denylist. These pass S4: `-like '*target\debug*' -xor $true`, `-bor 1`, `($_.Path -like '*target\debug*') -eq $false`, `-like '*' + 'target\debug'`. OWN_KILL also swallows a tail like `| Stop-Process -Name claude`. `-clike` is a false positive. — allowlist the two exact filter forms (`Where-Object Path -like '<pat>'` and `{ $_.Path -like '<pat>' }`), with nothing after Stop-Process.
LOW  docs/guard-proposal/orch_guard.py:107 (CODE_ACTS open mode) — a write mode that isn't a quoted literal gets through: `print(1, file=open('x', m))` with `m='w'`, `chr(119)`, `'r'+'+'` and `*'w'` all pass in a protected folder. — fixed for free if the exception is dropped (MED above). Otherwise treat any open( with a second argument or mode= as acting.
LOW  docs/guard-proposal/test_orch_guard.py:327 — `shutil.rmtree(TMP, ignore_errors=True)` leaves TMP\main behind on Windows (git's read-only object files), so the rr1/rr2 temp-dir LOW is still open. All 5 of this review's runs leaked one. — use an onexc handler that chmods and retries, or TemporaryDirectory, and don't ignore errors.
LOW  777d039 (commit trailer) — `Co-Authored-By: Claude Sonnet 5.5`. Playbook §1 says code is written by Opus medium, and the brief's trailer is the Opus line. — say in the next report which model built this; use the brief's trailer on the fix commit.
```

Not reviewed / not run: a real cargo build through release.py; replay.py; the proposal in a live Claude Code
session; deliberate obfuscation (`'.git/ho'+'oks'`, `__builtins__.__dict__['ex'+'ec']`), which a speed bump isn't
meant to stop (noted, not a finding). The os.listdir read in a protected folder is blocked; that's a false positive, but it fails closed.

### review-guard-1-rr2 (c04a53e) and review-release-1 (45c6ccf release tool): both FIX-REQUIRED
Fresh Opus diff-only review. `git diff main..c04a53e` also shows main's newer commits in reverse (src/app.rs,
xws_app.rs, ui/app.js), so I reviewed `git diff main...c04a53e` (merge-base 80b10b2): playbook §2, guard-proposal
README/orch_guard.py/test table, privacy-scan, test_hooks.py. Also reviewed in full: tools/guard/release.py and
test_release.py at 45c6ccf, with release.ps1 and installer/src/main.rs read for their assumptions.
Ran everything in a throwaway clone at c04a53e under %TEMP%; nothing installed. The clone (21 MB) was deleted afterwards,
along with its orchguard-*/orch-release-* leftovers.

What ran:
- `test_orch_guard.py` **214/214 ok**; `test_hooks.py` **33 OK**; `test_release.py` **7 OK** (the real release.ps1 +
  release-check.ps1 refuse an unreviewed commit before cargo).
- 34 probes aimed at the new python -c exception and the rr1 fixes: findings below.
- Mutations, all **killed**: `.SendKeys(` removed (1 fail), --git-dir tracking off (2), _names_guard off (4), the python -c
  exception off (1: a replay pass-case reading transcripts), OWN_KILL used as a blanket exemption again (1);
  release.py: the not-on-main check off (1), the lock without O_EXCL (1).

rr1 findings: all closed.
- The allow file / guard written by python -c, [IO.File], New-Item, mv source: **closed** (the test cases block; mutation killed).
- S4 exemption: **closed** (only the Get-Process | Where-Object …target\debug… | Stop-Process form; comments stripped; mutation killed).
- Work after a cd into a protected place: **closed** (anything not read-only is blocked; but see the new MED).
- WScript .SendKeys(: **closed** (mutation killed).
- LOWs: commit -nm, `reset HEAD~1 --`, push --tags/--all, the cd-back and --git-dir S1 cases, README exec form, playbook §2, the test's temp dir: all **closed**. The surname is now in the pattern, but see the new MED.

```
MED  docs/guard-proposal/orch_guard.py:424 (+:356, :96) — the new exception ("an interpreter -c with no WRITE_HINT is a read") and the same gate in _names_guard make WRITE_HINT an allowlist of write calls, and most ways to act are missing from it. These pass: `cd /d/dev/OtherProj && python -c "import os; os.system('touch x')"`, `… subprocess.run(['git','commit','-am','x'])`, `os.makedirs`, `os.rmdir`, `runpy.run_path('tools/coord.py')`, `import coord; coord.claim()`, and in the app data dir `python -c "import sqlite3; …execute('delete …')"`. For H6: `python -c "import os; os.system('echo {} > .git/orch-guard-allow.json')"`, `subprocess.run(['cp','x','.git/hooks/pre-commit'])` and `__import__('os').system('rm .git/hooks/pre-commit')` pass. It also blocks the reads it was meant to allow, because `open(` counts as a write: `python -c "print(open('README.md').read())"` in a protected folder is S2, and reading the guard that way is H6. — invert it: count python -c as a read only when its text has no import other than json/sys/pathlib/re and no os./subprocess/shutil/sqlite3/runpy/__import__/exec/system and no open(…,'w'|'a'), and recursively check strings passed to os.system/subprocess. For guard paths, any interpreter -c that names one is H6. Add the probes above as table rows.
MED  tools/hooks/privacy-scan:8 (+ tools/hooks/test_hooks.py:210) — the user's surname is now committed (split into two string pieces), and together with the first name already in the pattern the full name can be read off the source. The repo's origin is on GitHub. The playbook (§5 rule 1) keeps the scan pattern in HANDOFF.md, outside the repo, for this reason. rr1's LOW asked for "pieces like the others", and that advice was wrong. — before this reaches main or is pushed: drop the surname from both files, and have privacy-scan also read extra words from an untracked file (e.g. <git common dir>/orch-privacy-words, one per line, which install-hooks -Check reports if missing); the test writes its own word to a temp copy of that file.
LOW  orch_guard.py:96 (OWN_KILL) — the exempt form doesn't check the operator, so `… | Where-Object Path -notlike '*target\debug*' | Stop-Process` (kills everything BUT our instance, i.e. the installed app) and `{ $_.Path -like '*target\debug*' -or $true }` pass S4. — require `-like` and no -not/-or/-and in the filter.
LOW  orch_guard.py:291 — `git push --follow-tags origin main` is refused by H1; the release owner may want it. — allow --follow-tags with origin main.
LOW  docs/dev-playbook.md:67 — still says "Details and the settings snippet are in tools/guard/README.md"; the snippet is now in docs/guard-proposal/README.md.
```

release.py / test_release.py (45c6ccf):
```
HIGH tools/guard/release.py:102 — build() sets CARGO_TARGET_DIR=%TEMP%\orch-release-target for release.ps1, but the installer embeds the app with include_bytes!("../../target/release/orchestrator.exe") (installer/src/main.rs:12, i.e. <worktree>\target\release), and release.ps1:34 copies <worktree>\installer\target\release\orchestrator-setup.exe. With the target dir moved, the fresh worktree has neither file, so the installer build (or the copy) fails on every real release. It fails closed (nothing is published), but the tool can't do its one job, and the fallback is running release.ps1 by hand. Found by reading; I didn't run cargo. test_release.py uses a fake release.ps1, so it can't see this. — drop the CARGO_TARGET_DIR override (or also pass the path through to the installer build and the copy), and add a test that the env given to release.ps1 leaves the paths release.ps1/installer expect intact, or a slow opt-in real-build test.
LOW  release.py:99 — when the temp worktree already exists, the error says "inspect and remove it yourself", but the finally block then runs `git worktree remove --force` on it, deleting what you were told to inspect. — raise before the try, or skip the removal when this run didn't create it.
LOW  release.py:66 (+:139) — a corrupt "since" in the lock (non-number) raises an uncaught ValueError (traceback, not the "another release holds the lock" message). — float() in a try; treat unreadable as stale-eligible.
LOW  release.py:140 — --owner is whatever the caller types, so any thread can unlock another's lock by using its owner string. Fine for a speed bump; say so in tools/guard/README.md.
LOW  release.py:102 — the shared, fixed CARGO_TARGET_DIR (if kept) is reused across releases of different commits; with RUSTFLAGS path remapping that's fine for cargo, but say so, or use a per-sha dir.
```

Not reviewed / not run: replay.py; a real `cargo build` through release.py (the HIGH is from reading release.ps1 and
installer/src/main.rs); release-check.ps1 itself (only seen refusing in the test); the proposal in a live Claude Code
session.

### HANDOFF (reviewer rotation)
Updated after rr3 (777d039). The rr3 reviewer did 1 review and can take rr4. rr4 is diff-only over the fix commit, against
the 2 MED + 6 LOW of rr3. This is past three rounds, so prefer the fail-closed simplification: drop the python -c exception,
and have the hooks refuse when privacy-scan errors. The release tool has PASS. Earlier note, still useful. Look first at:
(1) every "counts as read" exception in orch_guard.py (WRITE_HINT is an allowlist of writes; test os.system/subprocess);
(2) no personal words in committed files, even split into pieces; (3) release.py against the real release.ps1 and
installer paths, not the fake build script. Run the three suites in a %TEMP% clone; the hook suite takes about 1 min.

### review-guard-1-rr1: 45c6ccf (diff-only re-review): FIX-REQUIRED, 0 HIGH, 4 MED, 7 LOW
Fresh Opus re-review of the review-guard-1 findings against 45c6ccf. The command hook moved to
docs/guard-proposal/ (proposal, not installed); tools/hooks gained test_hooks.py; tools/guard now holds only release.py.
Ran everything in a throwaway clone of 45c6ccf under %TEMP%. Nothing was installed for real: the hooks went only into
the test suites' own temp repos. The clone (21 MB) was deleted afterwards, along with the 10 temp dirs this run leaked.

What ran:
- `python -I docs/guard-proposal/test_orch_guard.py`: **181/181 ok**. `python -I tools/hooks/test_hooks.py`: **32 tests OK** (57 s).
- 158 probe cases against the proposal's `evaluate()`: 136 ok, 22 misses (findings below), 0 false positives in the set.
- Guard mutations (each alone, restored, `cmp`-checked), all **killed**: inline H rules allowed (3 fail),
  is_guard_path False (10), _writes False (3), push_ok True (11), S6 text-only skip off (4), no-verify H6 off (3),
  own-instance exemption off (2).
- Hook mutations against test_hooks.py, all **killed**: pre-push scans HEAD again (2 fail), pre-merge-commit merge
  skip removed (1), privacy-scan `!inhunk` header guard removed (1).

Earlier findings:
- HIGH README.md:281 relative path: **closed (re-scoped)**. The hook isn't installed, and docs/guard-proposal/README.md:50 uses ${CLAUDE_PROJECT_DIR} and explains why.
- HIGH self-serve H6: **closed for inline** (H rules and ALL are refused inline, killed by mutation; the Write/echo/`allow` paths are H6). The remaining gap is the MED below.
- MED redirect counts as read-only: **closed** (_writes; mutation killed).
- MED env/~ path forms: **closed** for named paths ($LOCALAPPDATA, ${env:…}, ~, $HOME, $env:USERPROFILE probes blocked). A regression after cd is the MED below.
- MED PowerShell kill forms: **closed** (-ProcessName, kill -Name, gps|spps, -im all blocked). The new exemption is the MED below.
- MED I1 false positives: **closed** (grep, git log --grep, commit text and the guard's own test pass; mutation killed). A regression is the MED below.
- MED pre-push scans HEAD: **closed** (stdin refs; 2 tests; mutation killed).
- MED pre-merge-commit 30-file limit: **closed** (MERGE_HEAD / hook-name skip; test; mutation killed).
- MED --no-verify/hooksPath: **closed** (H6; mutation killed); `-nm` bundle is a LOW below.
- MED hooks untested: **closed** (32 tests incl. a Mutations class; my 3 extra hook mutations killed).
- LOWs: closed: G1 forms, G3 forms (now H1), G4/S3 forms and the $TEMP false positive, A3/S7 comment/empty/cp, W1 OtherProjyard and quoted text, the override read from quoted text, I2/S5 name list and aliases, the H6 diff false positive, the pre-commit printf and .env.example, the "++ " header. Still open: the test leaks temp dirs, and the surname is not in the pattern. Partly open: G2/S1 (below).

```
MED  docs/guard-proposal/orch_guard.py:316 (+:423) — the allow file (and the guard) can still be written with inline code, because write_targets() drops quoted prose: `python -c "import json;json.dump({'H6':9e12},open('.git/orch-guard-allow.json','w'))"`, `[IO.File]::WriteAllText('.git\orch-guard-allow.json', …)`, `python -c "open('docs/guard-proposal/orch_guard.py','w')…"`, `New-Item -Force -Path .git\orch-guard-allow.json -Value …` and `mv .git/hooks .git/h2` (only the mv target is checked) all pass. That grants any H rule for an hour. — H6 whenever a non-read-only segment's full text (quotes included) names orch-guard-allow, the guard file or .git/hooks; count mv/Move-Item sources too.
MED  docs/guard-proposal/orch_guard.py:430 (+:93) — the S4 own-instance exemption looks for ORCH_HOME / target\debug anywhere in the command (comments included), so `$env:ORCH_HOME='…'; taskkill /F /IM orchestrator.exe` (a realistic test cleanup) and `taskkill /IM orchestrator.exe # target/debug` pass, and /IM kills the installed app too. — exempt only the pipe form whose filter names our path (Get-Process … | Where-Object Path -like '*target\debug*' | Stop-Process); never pkill/killall/taskkill /IM/-Name.
MED  docs/guard-proposal/orch_guard.py:389 — after `cd` into a protected place, only a short "writer" list is blocked. `cd /d/dev/OtherProj && touch x`, `… && cargo build`, `… && python tools/coord.py claim`, `Set-Location D:\dev\OtherProj; New-Item x`, `cd ~/other-ws && npm install`, `cd $env:LOCALAPPDATA\Orchestrator; New-Item x`, and a session whose cwd is D:\dev\OtherProj running `touch x` all pass. That's a regression: the old guard blocked these. — inside an inherited S2/H4/H5 place, block every segment that isn't is_read_only().
MED  docs/guard-proposal/orch_guard.py:82 — S6 no longer matches the most common PowerShell injection, `(New-Object -ComObject WScript.Shell).SendKeys('a')` (the old \bSendKeys\b caught it). The rule protects the user's screen. — add `\.SendKeys\s*\(` (and AppActivate on a COM object) plus a table case.
LOW  docs/guard-proposal/orch_guard.py:468 — `git commit -nm x` (bundled -n) skips the hooks unblocked. — match -[a-zA-Z]*n[a-zA-Z]* for commit.
LOW  docs/guard-proposal/orch_guard.py:299 — reset_ok() returns True whenever "--" is present, so `git reset HEAD~1 --` (moves HEAD) passes S1 (the ref guard still stops main moving back). — with "--", require no positional before it.
LOW  docs/guard-proposal/orch_guard.py:292 — `git push --tags` and `git push --all origin` pass H1 although H1 means "only plain push / origin main / one release tag". — refuse --all, --tags, --mirror (pre-push still scans them).
LOW  docs/guard-proposal/orch_guard.py:351 — S1 still misses `cd <wt> && git status && cd <main> && git reset --hard` (probe; not root-caused) and `git --git-dir=<main>/.git reset --hard` from a worktree. — add both as table cases and fix.
LOW  docs/guard-proposal/README.md:50 — the snippet uses the shell form with the placeholder inside a string; the hooks doc says to use exec form (`"command": "python", "args": ["-I","-S","${CLAUDE_PROJECT_DIR}/tools/guard/orch_guard.py"]`) whenever a path placeholder is used. "MultiEdit" in the header/matcher isn't a listed tool (harmless).
LOW  docs/dev-playbook.md:61 (+:64) — still describes the old setup: ORCH_ALLOW_MAIN_SRC_COMMIT and "src/ or ui/" (the hook now uses ORCH_ALLOW_MAIN_COMMIT and also refuses tools/, installer/ and Cargo.*), an installed tools/guard/orch_guard.py with rules G1–I2, and `allow … --why`. Threads follow the playbook. — update §2 to the new layout and names. (Note: 45c6ccf itself committed tools/ in the main checkout; the new pre-commit would refuse that, but the real repo still runs the older installed hook.)
LOW  docs/guard-proposal/test_orch_guard.py:15 (+ tools/hooks/privacy-scan:8) — still open from review-guard-1: the table test never removes its mkdtemp dir (one leaked per run), and the privacy pattern still lacks the user's surname.
```

Not reviewed / not run: tools/guard/release.py and test_release.py (new in 45c6ccf; not part of this brief); replay.py
(read-only transcript replay, not run); the proposal inside a live Claude Code session; install-hooks.ps1 with
core.hooksPath set (it writes to <common>/hooks regardless). The hooks part (tools/hooks, install-hooks.ps1) has no
HIGH or MED left. Taken alone it would be PASS-WITH-NITS. All four open MEDs are in the uninstalled proposal and must be
fixed before it is installed.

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
MED  tools/guard/orch_guard.py:172 (+:53, :164) — A2 misses `$LOCALAPPDATA/Orchestrator` (bash) and `${env:LOCALAPPDATA}\Orchestrator`; W1 misses `cd ~/other-ws`, `$HOME/other-ws`, `$env:USERPROFILE\other-ws` (the natural ways to name it) and a Write to `~/other-ws/x`. — one expand() helper used by A1/A2/W1/G4 that resolves ~, $HOME, $X, ${X}, $env:X, ${env:X}, %X% from os.environ before matching.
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
LOW  tools/guard/orch_guard.py:164 — W1 is a prefix match: `D:/dev/OtherProjyard` is blocked; quoted text (`gh issue create --body "like D:/dev/OtherProj"`) is blocked; a session whose cwd already is D:\dev\OtherProj isn't checked. — match on a path boundary, use strip_quoted text, check cwd too.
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
- 2026-12-12 | review-guard-h6 | c40e649 | PASS-WITH-NITS | no bypass found (env/&/call/cmd -c/bash -c/py/-c/newline/CRLF/NUL/VT/#/Unicode seps/../abs paths all still H6; skip only gates _names_guard in 1-seg fullmatch); suite 296/296; mutations: no-skip -2, match -5, owner \S -2 FAIL as wanted; [ \t]->\s and dropping len(segs)==1 survive (each layer backs the other); LOW :115 (?i)+Unicode \w lets U+017F match s and non-ASCII owners, prefer (?a)/case-sensitive literals; LOW :453 strip() eats Unicode ws, harmless; LOW test :315 .\tools and w1/worker-1 cases never hit the allow (pattern takes ./ only)
- 2026-12-12 | review-guard-h6 | 42a6b26 | PASS | diff-only re-review of c40e649..42a6b26: re.ASCII|IGNORECASE + strip(" \t") close both LOW nits, .\ test now real; suite 307/307; mutations: drop re.ASCII -4, strip() -2 FAIL as wanted; len(segs)==1 mutant survives and is equivalent (confirmed: segments() splits only on \n ; && || | & and mask/comments need quotes, <<, @ or #, none in the ASCII-only pattern alphabet after a space/tab strip), kept as harmless defense-in-depth
