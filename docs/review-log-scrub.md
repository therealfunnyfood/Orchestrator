# Review log: scrub (private-app mentions)

- 2026-12-01 | scrub-chain (bookkeeping, see sections below) | 78eb344+12c9d70+4f2009b+b9e551c | PASS-WITH-NITS | Chain closed by scrub-rr3 b9e551c (PASS-WITH-NITS): rr1 closed the HIGH and both MED of 78eb344, rr2 closed rr1's MED, rr3 closed rr2's MED. Later hardening 4ebab7a has its own PASS-WITH-NITS (rr4).

- 2026-12-01 | scrub | 78eb344 | FIX-REQUIRED | 1 HIGH, 2 MED, 4 LOW (Opus 5.5 medium, fresh)
- 2026-12-01 | scrub-rr1 | 12c9d70 | FIX-REQUIRED | diff-only re-review: HIGH + both MED + all 4 LOW closed; 1 new MED (loader fails open on read errors), 2 LOW (Opus 5.5 medium, fresh)
- 2026-12-01 | scrub-rr2 | 4f2009b | FIX-REQUIRED | diff-only re-review: MED (read errors) closed, both LOW closed; 1 new MED (decode errors still fail open), 2 LOW (Opus 5.5 medium, fresh)

### scrub: 78eb344 (36 files, diff vs main db9bd9c): FIX-REQUIRED, 1 HIGH, 2 MED, 4 LOW

Evidence: `cargo build` ok; `cargo test -q` 407 passed, 0 failed, 8 ignored; `node --check ui/app.js` ok;
`python -I docs/guard-proposal/test_orch_guard.py` 257/257 ok. Wire literals checked against db9bd9c:
the wire-prefix constant (src/phone.rs:19) and the legacy approval and pair test inputs (src/phone.rs:420, 461) unchanged (one occurrence each, before and after). Every other Rust/JS hunk is a
comment, a UI/error string, a test name or a test-fixture value (lessons fixture: the private app's name→`arbor`, its box name→`SITE-BOX`,
both sides of each assert renamed). docs/api-vectors.json: only the `"about"` prose line changed, regenerated from
src/api/vectors.rs:138 so the vector test still matches; no signing string or signature changed. `git grep -il <private-app name>`:
only src/phone.rs, docs/api-vectors.json, docs/local-ai-design.md, docs/local-ai/** (as intended). Moved docs:
both moved files in the private-docs folder outside the repo are identical to db9bd9c apart from CRLF line
endings (md5 matches after stripping \r; same line counts). phone-client-protocol.md keeps all headings and § numbers
(only the titles of §0, §1, §15 reworded); v1b2_limits_tests.rs include_str! passes. Added lines: no name/email/PC
name/hardware.

HIGH docs/guard-proposal/orch_guard.py:65 — this file is not just a proposal: .claude/settings.json:7 runs it as the
  live PreToolUse hook (`${CLAUDE_PROJECT_DIR}/docs/guard-proposal/orch_guard.py`; it fired during this review).
  `PROTECTED_WS` changed the private app's folder to a renamed private folder, so once merged, S2 no longer blocks using the real
  private workspace as a workspace (checked: the list now holds only two private folder names). Behaviour change.
  — Fix: keep the default list generic (e.g. a business workspace only, or empty) and read extra protected paths from a
  local, untracked config (e.g. an env var `ORCH_GUARD_PROTECTED_WS` or a file under ~/.claude) the user fills in;
  tests use a fixture path. Until then don't merge.
MED ui/app.js:4064 (pairing input placeholder) — `legacy-prefix|pair|…` is a format that doesn't exist; a user is shown
  a wrong hint for the bundle they paste. — Say "paste the phone's pairing bundle (text or JSON)".
  Same fake token in comments at src/phone.rs (module doc, legacy-signature doc) and src/api/vectors.rs (LOW there).
MED docs/dev-playbook.md:5, :8 and §10–§17 headings — the find-and-replace turned the source of the process rules into
  "the companion app" (`D:\dev\the companion app` is a broken path; a phone client is not where a rulebook comes
  from). — Say "another project's rulebook" / "(from an earlier project's playbook §3, §5)" and drop the path.
LOW "the the companion app" ×23: CHANGELOG.md:86, 131, 286, 309, 310, 322 (+2 more), README.md:137,
  docs/api-design.md:42, 59, 310, 323, 1186, 2436, 2476 (+2), docs/phone-client-protocol.md:17, 587 (+1),
  src/business.rs:1, ui/app.js:4077 (user-visible: "the the companion app companion on this PC"). `git grep -i "the the
  companion"` lists them. Also "companion app app/iPhone app/iOS app" (8 hits).
LOW docs/handoff-0.7.2.md:4 "the external review's C3–C5 (an external review)" and docs/handoff-0.7.1-part3.md:34
  "the only the companion app-facing change"; src/app/clients_app.rs:348 "a phone (companion app) (C1.5)".
LOW docs/api-design.md still names docs/ios-app-plan.md (l.1428, 2474, 2575, 2633) and review-log-api.md cites it, but
  the file left the repo. — Add one note where it's first cited that the plan is kept outside the repo.
LOW (pre-existing, not this commit) docs/local-ai/custom-llamacpp-plan.md:7 describes one PC's hardware (one 16 GB card,
  64 GB) and setup-playbook.md:63, 133, 139 / local-ai-design.md:51 use it as the example; no DESKTOP-/user-name hits.
  Another project's name and a business workspace's folder name are still named (playbook, guard) — out of this brief, for the orchestrator to decide.
  The private-docs folder is not a git repo (single copy; consider a backup).

### scrub-rr1: 12c9d70 (diff-only, `git diff 0f99178..12c9d70`, 19 files): FIX-REQUIRED, 0 HIGH, 1 MED, 2 LOW

Evidence: `ORCH_GUARD_ALLOW=S6 python -I docs/guard-proposal/test_orch_guard.py` 266/266 ok; `cargo test -q` 407 passed,
0 failed, 8 ignored; `node --check ui/app.js` ok. Mutation "loader ignores the file" (`entries += f.read().splitlines()`
→ `pass`), run on a temp copy of docs/guard-proposal (the live hook blocks editing the guard in place): 230/266, 36 rows
FAIL incl. all S2 OtherProj/other-ws rows and 3 local-config steps → killed; original sha256 unchanged.
Earlier findings: HIGH closed (DEFAULT_PROTECTED is empty; the list comes from ORCH_GUARD_PROTECTED + ~/.claude/
orch-guard-protected.txt, additive only). MED ui/app.js:4064 closed ("Paste the phone's pairing bundle (text or JSON)").
MED dev-playbook closed ("another project's playbook", path dropped). LOWs closed: `git grep "the the \|companion app
app"` hits only this log; api-design ios-app-plan note added.
Guard probes (orch_guard.evaluate with the real REPO/HOME; the file was never created): H6 blocks Write/Edit/MultiEdit/
NotebookEdit on the file in exact, UPPER and forward-slash forms; Bash rm/mv/cp/`: >`/echo >, `cd ~/.claude && rm …`,
`cd .. && rm .claude/…`, python -c naming it; PowerShell Remove-Item $env:USERPROFILE…, Rename-Item ~\…, New-Item
-ItemType Directory, mklink /J, icacls. ORCH_GUARD_PROTECTED: the hook inherits Claude Code's env; an agent's own
commands can't change it, a settings `env` is H6, and it can only add → no shrink path. Normalisation: `D:/Dev/Foo/`
protects `d:/DEV/foo/sub/x`, `/d/dev/foo/sub`, a Write to a subpath and the 8.3 form; `D:\dev\foobar` correctly not
matched; relative and drive-root entries skipped (documented).

MED docs/guard-proposal/orch_guard.py:141 — `except (OSError, ValueError): pass` treats every read error like "no
  file". Checked: a directory at the path → load_protected() returns [] (PermissionError on Windows); an ACL deny, a
  sharing lock from an editor or a bad drive does the same. Every folder the user listed silently stops being
  protected, against the playbook's fail-closed rule. — Catch FileNotFoundError only; on any other error fail closed
  (block every non-read shell command and every Write with "can't read the protected-folder list; fix it in your own
  terminal"), plus a table row (directory at the path → blocked) and a mutation of it.
LOW docs/guard-proposal/orch_guard.py:375 (is_guard_path; norm :59) — H6 on the new file has the same gaps as on
  ~/.claude/settings.json (parity with the existing H rules; speed bump by design), all verified passing: globs
  (`rm ~/.claude/orch-guard-p*`, `Remove-Item $HOME\.claude\orch-guard-*`; same for `rm ~/.claude/settings.js*`),
  a Write to `\\?\c:\…` or `\\localhost\c$\…` (same for settings.json), a trailing `.` or `::$DATA`, the 8.3 name,
  `f=orch-guard-; rm ~/.claude/${f}protected.txt`, python -c that splits the name, and moving or deleting the parent
  (`mv ~/.claude ~/.claude.bak`, `rm -rf ~/.claude`). This file is the one whose loss turns S2 off quietly. — In norm()
  strip `\\?\` and trailing dots/`:stream`; count a glob under ~/.claude, and any move/delete of ~/.claude itself, as
  H6. Not blocking.
LOW (carried, orchestrator's call) Another project's name and a business workspace's folder name are still named: docs/dev-playbook.md:3, 6, 9, 10, 32, 33,
  48, 75, 91, 112, and history in review-log-api.md / review-log-guard.md. No user name, PC name or personal path in the
  diff's added lines (outside docs/local-ai*, the only "desktop-" hits are "desktop-app"/"desktop-wide").

### scrub-rr2: 4f2009b (diff-only, `git diff b99dc98..4f2009b`, 7 files): FIX-REQUIRED, 0 HIGH, 1 MED, 2 LOW

Evidence: `ORCH_GUARD_ALLOW=S6 python docs/guard-proposal/test_orch_guard.py` 268/268 ok; `cargo test -q` 407 passed,
0 failed, 8 ignored (worktree also had someone else's uncommitted src/store.rs, src/api/v1_events.rs edits).
Mutation "catch-all again" (`except FileNotFoundError` → `except Exception: pass`): 266/268, both new local-config
rows FAIL → killed; file restored, sha1 identical to before. Probes (load_protected on temp files; the real
~/.claude file was never created): missing → [] (ok); directory, junction to a directory, dangling junction, ACL
read-deny → ProtectedListError (ok). Hook: the PROTECTED_ERROR check sits before the allow/override loop, so
ORCH_GUARD_ALLOW can't lift it (test row confirms); env var can only add; normal calls unchanged when the file is
absent (all 268 rows). Earlier MED closed for OS errors. LOWs closed: no other-workspace names left in
dev-playbook.md / review-log-api.md / review-log-guard.md; path aliases are in README Known limits. `git grep -in
"<private-app>|<business-ws>|<other-ws>|<user>|DESKTOP-"` (excl. docs/local-ai*, src/phone.rs, docs/api-vectors.json):
only this log (now reworded) and dev-playbook.md:4 "desktop-app" (false hit).

MED docs/guard-proposal/orch_guard.py:145 — `errors="replace"` means a decode error never fails closed. Checked: a
  UTF-16 file (what Windows PowerShell 5.1 `>`/Out-File and Notepad "Unicode" write) returns [] with no error, so
  every listed folder silently stops being protected; a cp1252 byte yields a garbled path (`d:\dev\caf�`) that
  protects nothing real. — Decode strictly (drop errors="replace"; keep utf-8-sig), or decode a UTF-16 BOM
  explicitly; turn UnicodeDecodeError into ProtectedListError; add a table row (UTF-16 file → blocked) and say
  "UTF-8" in the README.
LOW docs/guard-proposal/orch_guard.py:147 — a dangling symlink at the path raises FileNotFoundError and is treated as
  "no file" (fail open). Writing it is H6, so low risk. — If os.path.lexists(path) is true, raise instead of pass.
LOW docs/guard-proposal/orch_guard.py:594 — the fail-closed check runs after check_shell/check_write; an exception there
  exits 1 (fail open) before reaching it. — Move the PROTECTED_ERROR check to the top of evaluate() for the guarded tools.

### scrub-rr3: b9e551c (diff-only, `git diff 90650f6..b9e551c`, 3 files): PASS-WITH-NITS, 0 HIGH, 0 MED, 2 LOW

Evidence: `ORCH_GUARD_ALLOW=S6 python docs/guard-proposal/test_orch_guard.py` 273/273 ok (dangling-link row ran, not
skipped); `cargo test -q` 407 passed, 0 failed, 8 ignored. Mutations: main()'s crash `sys.exit(BLOCK)` → `sys.exit(1)`:
272/273, "a crash of the hook blocks the call" FAILs → killed; excepthook `os._exit(BLOCK)` → `os._exit(1)`: 273/273 →
survives (see LOW 2). Both restored, sha1 identical (d907918…). Probes (load_protected on scratch files): UTF-16 BE/LE
with BOM, UTF-32 BOM, UTF-8-sig → read; odd-length UTF-16, cp1252 byte → ProtectedListError; a copy of the hook with a
raise at top level exits 2 with "crashed, so this call is blocked". The user's real list file (read only, unchanged)
loads exactly 3 entries and PROTECTED_ERROR is empty; piping JSON to the hook: a Write and a `touch` inside a listed
folder → exit 2 (S2), `echo hi`, a Read there, and a Write in scratch → exit 0 with no output; nothing was written.
Earlier findings closed: MED (strict decode → fail closed), LOW dangling link (lexists → raise), LOW :594 (the
PROTECTED_ERROR block now runs first, for guarded tools only; other tools still return 0 as before).

LOW docs/guard-proposal/orch_guard.py:150 (_decode_list) — UTF-16 with NO BOM is valid UTF-8 (ASCII + NUL bytes), so
  every line holds a NUL, is skipped as malformed, and the list silently becomes [] (checked: LE and BE both → []). Rare
  (Notepad, PS 5.1 `>`/Out-File/Set-Content -Encoding Unicode all write a BOM), but it is the same silent fail-open as
  the earlier MED. — Raise ProtectedListError if the decoded text contains "\x00"; add a table row.
LOW docs/guard-proposal/test_orch_guard.py:430 — both crash rows go through main()'s except, so the import-time
  excepthook (orch_guard.py:47-54) is untested (mutation survives). Also a SyntaxError in the hook still exits 1 (Python
  can't run the hook at all); README:51 says any crash blocks. — Add a row running a copy with a top-level raise (or
  PROTECTED_FILE pointing at a file that makes load_protected raise a non-ProtectedListError), and note the syntax
  error case in Known limits.
Nit: the S2 block message could add "save it as UTF-8" when the cause is a decode error.

## scrub-rr4 4ebab7a (diff-only re-review of 147b413..4ebab7a) — PASS-WITH-NITS
- NUL check in _decode_list is correct for both BOM and no-BOM paths; UnicodeError hint ("save it as UTF-8") covers
  UnicodeDecodeError too. Test fixture correctly drops its old NUL line. Startup-crash test (module-level raise in a
  copy) asserts exit 2. README known limit for a syntax error (exit 1) is accurate.
- Ran: guard tests (ORCH_GUARD_ALLOW=S6) 275 ok / 0 FAIL; a normal Bash call exits 0 silently; cargo test 407 passed.
- NOT run: the remove-the-NUL-check mutation and the load of the user's real protected-folders file — the live guard
  (H6) blocks commands that copy/edit the guard or name its config file. By reading: without the check, UTF-16-LE ASCII
  decodes as valid UTF-8, so the "UTF-16 with no BOM fails closed" row would fail. Needs the user's go to run.
- LOW: none new.

(wording generalised during the 2026-12-01 scrub)
