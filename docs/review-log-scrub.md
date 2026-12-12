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

---

# Review log: output scrubber sink (plan-scrub-sink.md, K1–K4)

Note: this is a different feature from the "scrub (private-app mentions)" entries above. It shares the file
because the brief named this file.

- 2026-12-12 | scrub-sink plan review | none (docs/plan-scrub-sink.md, uncommitted, at main 2680a21) | FIX-REQUIRED | 2 HIGH, 7 MED, 6 LOW (Opus 5.5, fresh)

### scrub-sink plan review (2026-12-12): FIX-REQUIRED

Checked against the code at 2680a21 by grep and read this turn. Nothing was built or tested. The direction is
right: one producer-side `StreamScrub` in the Hub plus one log appender. The plan needs these edits before
building: the bus guard must be enforced by the compiler, the flush semantics must be decided once for /ws and v1,
and the scan specs need tightening.

**HIGH**

- **H1 §2.3 `no_raw_bus_send` (l.94-95) can't work as written, so the design isn't fail-closed for producers.**
  `Hub.tx` is `pub` (`events.rs:19`), so any code can `app.hub.tx.send(raw)`. The text scan `tx.send(` also matches
  about 15 unrelated channel sends in non-test code (`app.rs:1125,1133,1301,2717`, `setreq_app.rs:730`,
  `xws_app.rs:431`, `local_setup_app.rs:266`, `runner.rs:245,722`, `native_qr.rs`, `preview/*`, `web.rs:869,878`).
  An allowlist wide enough to pass them (by file or substring) would also hide M8's planted send in `app.rs`.
  `Event::default().data(` matches **zero** sites, because every site chains `.id()`/`.event()` first. There are
  9 SSE constructions, not 2: `v1_events.rs:192,194,259,310`, `web.rs:685,687,694,869,878`. The WS egress
  `socket.send(Message::Text` at `web.rs:262,270` isn't covered either.
  **Fix:** make `tx` private, add `Hub::subscribe()` and move the 17 `.tx.subscribe()` sites to it (production:
  `web.rs:255,668` and `v1_events.rs:239`; the rest are tests). The compiler then enforces the rule, and the scan
  becomes a backstop that checks `tx` stays non-`pub`. Rewrite the SSE/WS scan as "`Event::default()` and
  `Message::Text` only at the listed lines (exact match)". Add a planted-violation self-test for each.
- **H2 §2.2 (l.83-89): flush/reset semantics contradict "wire output stays byte-identical".**
  /ws today *drops* the held tail at `draft_reset` and at a saved `"kind":"text"` (`web.rs:226-231`: "the held
  text is never shown"), and flushes only at `turn_ended`. v1 is part-aware (`push_part`) and flushes at
  `turn_ended` (`v1_events.rs:279-291`). The plan flushes at `message_start` and `turn_end`. Under that rule the
  window gets a stale part-1 delta after part 1's saved text, so the golden `ws_output_golden` fails or the UI
  shows a ghost draft. The plan also never says what the producer does on a saved `text` event (that goes through
  `emit`, not `translate`). It doesn't say what happens to a delta with no running turn either (`translate`
  `:276-284` sends one without `turn_id`; /ws drops it today); it should be dropped.
  **Fix:** state one event table (delta / message_start / saved text / turn_end / no-turn delta → hold, flush, drop
  or reset) and say which consumer-side rule stays (for example, /ws ignores a flushed delta whose `part` is older
  than the current draft). Also state that `translate`, `turn_start` and `turn_end` keep their signatures, so
  callers inside the fenced ranges (`app.rs:1672`, `:2186`) and `app.rs:1182,1195` stay untouched.

**MED**

- **M1 §2.1 l.65-68 + §3 K1 l.107 + §7 l.166: "app.rs only at 2636 (+1 line)" is inaccurate.**
  The union set also has to *drop* a secret, at `mcp_turn_end` (`app.rs:2621`, `remove`) and on replace (`:2636`
  `insert` returns the old value). Otherwise every turn adds a 40-char secret forever, and `redact` cost grows
  with uptime on every event and delta. The token has to be registered in `App::new` (`app.rs:485-~600`), next to
  SW2 A1's fenced `app.rs:600-640`. Name the exact lines (2620-2622, 2636, and one line in `new` below 600), and
  keep the `len >= 16` floor that `v1_scrub` applies to the token and MCP secrets (`v1_app.rs:320`).
- **M2 §2.1 l.67-68 vs §1 l.58: the global-state problem comes back.** The Hub's sink reads the process-global
  set, and every `test_app()` registers its token and MCP secrets into it. The K2 tests then depend on the global
  again, which is exactly the masking bug §1 cites. **Fix:** inject a set handle into `Hub::new` (the App passes
  its own), and keep the global only for the `vault::redact` delegate.
- **M3 §2.3 l.96-98 `text_logs_go_through_scrub` misses sinks and idioms.** These `append(true)` writers aren't
  in its allowlist: `notify.rs:46` (fake notification log) and `app.rs:4199` (`ledger.csv`, holding the
  user-chosen thread name and tag). The scan fails on them or needs undocumented entries. The pattern also misses
  `write!`/`f.write(`, `File::create` + write, `fs::write` of text, and child output sent to a file with `Stdio`
  (`local_supervisor.rs:577` `local-ai/server.log`). Add the missing rows to §1 (ledger, fake log, server.log, the
  MCP-streamed SSE at `web.rs:869-878`, WS `Message::Text`), each with in or out of scope and a reason.
- **M4 §2.3 l.99-101 cut-scan gaps: no rule for telling the cases apart.** A precision-format scan hits about 78
  `{…:.N}` sites in non-test src, mostly floats (`{:.4}`, `{:.1}`), and a text scan can't see types. `skip(`,
  `take_while(`, `.nth(`, `lines().next()` and `split_whitespace` give about 70 hits, mostly legit parsing. Specify
  the narrowing the way `is_cut` already does it (only on `.chars()`/`.char_indices()`/`.bytes()` chains, and
  precision only with `*`/`$` or on a non-numeric-looking arg). Otherwise plan for an allowlist of more than 100
  rows. Statement-split chains are already joined by `code_lines` (`vault.rs:776-777`), so the real residual is
  cuts through an intermediate variable. Say that a text scan can't catch those, and add the "shape before redact"
  class (§1 l.54-56) to the scan or to the open risks. It's named but has no guard or test.
- **M5 §5: some guards have no mutation.** Missing: planting a raw `OpenOptions…append` writer in `tasks.rs`,
  which must fail `text_logs_go_through_scrub` (M7 only removes redact *inside* `log_append`, which a call-site
  scan doesn't see); a 4th `audit_append` caller and removing redact from `audit`, which must fail the caller
  allowlist; making `tx` `pub` again or adding an SSE `Event::default()` site, which must fail the SSE/WS scan;
  flushing at `draft_reset` against the H2 table; and a no-turn delta reaching the bus.
- **M6 §3 K3 l.109 + §9 Q3 l.195: the legacy route audit is unbounded.** `web.rs:98-190` registers about 70
  routes, so the "~5 routes" threshold will be exceeded. Decide the reply-helper or layer approach now. Some
  window replies legitimately carry the token (preview URLs: `app.rs:763` `view_json(..., &self.token)`), so
  union-scrubbing them breaks the window. A router-level layer touches `web.rs` around 152, which is a Brain v2
  range (§7 l.172).
- **M7 §8 ETA: the likely estimate is optimistic.** H2 reconciliation, about 150 scan hits to triage (M4), about
  70 routes to audit (M6) and the extra live-check legs push it out. Likely **2–3 days**, worst **4 days**, not
  1.5–2 / 3.

**LOW**

- L1 §3 K2 l.108: the web.rs range should be 206-275, because `pump` (`:254-275`) creates the `TurnScrub` and
  handles lag. K3's "not 206-260" then becomes "not 206-275". The v1_events range also needs 239 and about 300-312
  (`lagged`).
- L2 §2.1 l.74-76: `log_append` must return `Result`, because the `tasks.rs` callers use `?` (`:318`, `:345`).
  Task logs are multi-line markdown, so it should redact each line and flatten each line, not join the whole
  entry into one line. Keep redact-then-flatten.
- L3 §4 K2 l.121: "every byte offset" should be every *char* boundary. Include a secret with a non-ASCII char and
  one with a quote or backslash (the escaped form is longer than the raw one), and a split across a `part`
  boundary.
- L4 §9 Q1 / §2.2: with the union set, the window's hold goes from `vault::max_len()-1` (0 when there are no vault
  secrets) to at least 39 chars (MCP secret 40), so the live draft always lags. That's user-visible: note it in
  the CHANGELOG. The union also changes all 94 `vault::redact` sites (transcripts get `[redacted]` for the
  token). Say this explicitly.
- L5 §7 l.164-168: K must also merge before SW2 **B0** (Wave B's first slice, alone, "ws_of call sites
  everywhere"), not only before A4. SW2 A5's `vault.rs:372-380` will shift after K1 and K4. Tell the SW2 planner.
- L6 §6 l.149-153: the live check seeds only a vault secret. Add the token split over deltas (the v1-only case
  today), and `local-ai/server.log` if M3 keeps it in scope.

**Verified as claimed**

- Split-across-chunks test: present (K2 `secret_split_across_deltas_never_on_bus`, 1–4 deltas).
- `audit_append` callers: exactly the three listed (`app.rs:4522`, `clients_app.rs:309`, `setreq_app.rs:565`).
- `clients_app.rs:1053` is test code.
- Brain v2 (`lessons-brain`) touches `brain.rs` only at 15-17 and 800-822, which is disjoint from K3's 669-678.
- K files are disjoint from SW2 S0 (tests/, routes.rs), A2 (main.rs 1115-1121), A3 (mcp.rs) and P1 (api/v1.rs),
  and outside the fenced app.rs ranges 1530-1837, 2084-2285 and 3045-3134. A1 is disjoint only if M1's token line
  stays below 600.
- The existing cut scan already checks for stale allowlist entries (`vault.rs:838`). Keep that check when it
  moves.

- 2026-12-12 | scrub-sink plan re-review (rev 2) | none (plan uncommitted, src at 2680a21 = HEAD for src/) | FIX-REQUIRED | 1 HIGH, 3 MED, 3 LOW (Opus 5.5, fresh)

### scrub-sink plan re-review, rev 2 (2026-12-12): FIX-REQUIRED, 1 HIGH, 3 MED, 3 LOW

Checked against the source by grep and read this turn. Nothing was built or run. All 15 round-1 findings are
closed as mapped in §10. The exceptions are the new holes below; one of them (N1) is fail-open.

**HIGH**

- **N1 §2.1 + §3 K1 (`vault.rs:260-370`): the generation is bumped in the wrong place, so the cached set goes
  stale at startup.** `VALUES` has one writer, `refresh_values` (`vault.rs:222-246`). It's called from `load`
  (`:196`) and from 6 mutators (`:276, 288, 308, 320`, plus `set_key` `:347` and `clear_key` `:358`). The plan bumps
  only in set/remove/set_app/remove_app. Some redaction runs before `Vault::load`: `hub.mark_interrupted()` emits
  at `app.rs:546`, before the load at `:547`, and after K3 `config::log_line` redacts at `main.rs:1022`, before
  `App::new`. That builds the snapshot at gen 0 with no values. The load doesn't bump the generation, so vault
  values go unredacted everywhere until the first `set`. **Fix:** bump inside `refresh_values`. Add the test
  `snapshot_before_load_then_load_redacts` and a mutation (bump removed from `refresh_values`).

**MED**

- **N2 §2.2 turn_end row + §4: the table doesn't route the flush through the consumer gap rule.** Today `end`
  returns None for a turn the feed doesn't track: joined mid-way, gapped, lagged, evicted, or a v1 grant lost.
  After K2 the producer always broadcasts the flush. W and V must drop it unless it's `n == last+1` of a tracked
  turn. Otherwise the result isn't "== today" (ghost tail). Add that to the row, plus the goldens "joined mid-way
  → no flush" and "lag then end → no flush". Also, the v1 goldens must run with the Hub's set = the union.
  `v1_scrub` (`v1_app.rs:316-325`) is the union today, not vault-only.
- **N3 §2.2 / §3 K2 / §7: the test-site count and the disjointness claim are wrong.** There are 25
  `.tx.subscribe()` test lines in 13 files, plus 3 in `ws_tests`. The plan says 14. Among them: `mcp.rs:2310,2379`,
  which contradicts "K doesn't edit mcp.rs" (A3 and Brain v2 S3 edit mcp.rs; SW2 plan l.741 repeats the claim);
  `app.rs:7227,7324`, inside Brain v2's open-ended "4400+"; `preview/mod.rs:921`; and 6 in `needs_app/tests.rs`.
  **Fix:** list them all and correct §7 and SW2 l.741 (one-line test edits; merge serially).
- **N4 §2.1 / §3 K1: `set_extra("token")` shares a namespace with MCP thread keys.** "token" is a valid thread name
  (`app.rs:279-285`). For that thread, `mcp_secret("token")` replaces the API-token extra, and then
  `mcp_turn_end`'s `drop_extra("token")` removes it, so the API token goes out unredacted on the bus and v1. Use a
  typed key (`ApiToken | Mcp(key)`) and add a test `thread_named_token_keeps_api_token`. The extras also duplicate
  `App.mcp_secrets` (`app.rs:451`): make one store, or pin their agreement with a test.

**LOW**

- L-a §2.1 `Stamp`: the 4 stamps don't reproduce these byte for byte:
  - the fake log's tab after the time (`notify.rs:47`);
  - the ledger's `needs_newline` prefix, and the `\n` already at the end of `line` (flattening would turn it into
    a space) (`app.rs:4197-4200`);
  - the `row.ledgered` update.

  `Brain::log`'s symlink refusal (`brain.rs:672`) must stay at the caller. The golden test should cover all 6
  writers.
- L-b §5: no mutation for the consumer rule "W forwards a flush whose part is marked dropped". M14 plants only
  SSE; also plant a `Message::Text(` site.
- L-c §2.2: the `WsDraft`/`GapTrack` bound isn't stated (`TurnScrub` caps at 64). Clear on `turn_ended` and cap.

**Verified as claimed**

- H1: exactly 11 non-test `Event::default()`/`Message::Text(` lines, matching the list. The 3 `Sse::new` sites only
  wrap them. `events.rs` has only 2 `tx.send` (`:144`, `:179`). The token is a `new()` arg, so it's usable at 545.
- H2: the other rows match `ws_lines` (`web.rs:206-244`: /ws uses part 0, and `draft_reset`/`text` turn held text
  into ctx) and the v1 `push_part`/`flush` (`v1_events.rs:279-291`). No legitimate token is on the bus (`state` and
  `preview` events carry no URL).
- Look-around: the out-of-scope reasons are sound. `server.log` is written by the child and only read locally. MCP
  SSE replies go to the calling agent.
- Legacy audit: sound. The server binds only `127.0.0.1` (`main.rs:1032`), the guard checks Host and token
  (`web.rs:65-82`), and the direct-phone plan serves only `/api/v1`. No existing guard test was found, so K3 adds
  it.
- Scans:
  - precision: 79 hits, all `.0`–`.4`;
  - the char-chain rule yields exactly `local_eval.rs:688` and `test_scan.rs:23`;
  - `shape_before_redact`: 0 single-line hits.
- Split test cases: complete.
- app.rs 544-546, 2620-2622, 2636 and 4195-4201 are outside 1530-1837, 2084-2285, 3045-3134 and A1 600-640.
- ETA: 2–3 days likely, 4 worst. That fits the gate sums (about 21–25 h likely, about 45 h worst), plus about 1 h
  for these fixes.

### scrub-sink plan re-review, rev 3 (2026-12-12): PASS-WITH-NITS, 0 HIGH, 0 MED, 4 LOW

Scope: only rev 2's N1-N4 and L-a..L-c, via §10. Each fix was checked by grep and read at dbfa6d4 this turn. Nothing
was built or run, and no mutation was run (this is a plan).

**Closed**
- N1: `VALUES` has one writer (`vault.rs:235`, inside `refresh_values` 222-246). It's reached from `load` `:196` and
  `:276, 288, 308, 320, 347, 358`. Hub/load order is `app.rs:545-547`. Bump under the write lock + gen read before
  `VALUES` is race-safe (a stale tag only forces a rebuild). K1 has no mutator edits. The test and M18 are
  deterministic (no bump anywhere → the cache never rebuilds).
- N2: `end` returns `(part, last+1, text)` only for a tracked turn (`events.rs:522-528`). The W/V rule "tracked and
  `n == last+1`" reproduces that for joined, gapped, lagged, evicted and grant-lost turns. Goldens are listed; M20
  is listed. v1 goldens use the union set (= `v1_scrub` `v1_app.rs:316-325`, floor 16). The other bus reader
  (`web.rs:668`) is business-only and ignores deltas.
- N3: `.tx.subscribe()` = 28 lines (3 prod + 25 test in 12 files), plus `ws_tests:28, 47, 515` = 13 test files.
  This matches §2.2 line for line, and `app.rs:7227, 7324` sit in `mod tests` (from 6987). Brain v2 S3's mcp.rs
  ranges (692-712, ~1490-1506, 1057/1066, 1102-1104, 1577) are far from 2310/2379. The serial rule is sound.
- N4: all `mcp_secrets` users are covered: `app.rs:451, 579, 2621, 2636, 2642` and `v1_app.rs:310, 318`. There are
  none in tests. Callers of `mcp_secret` (`app.rs:2613`, `xws_app.rs:996, 1357`) keep the method. `App.token` is
  never reassigned, so an immutable `api_token` is right. The test, M21 and `one_mcp_secret_store` are present.
- L-a: all 6 formats match the source (`config.rs:455`, `tasks.rs:323, 352`, `brain.rs:676`, `notify.rs:46` tabs,
  `app.rs:4197-4200`). L-b: M19 and M14b are present. L-c: bounds, `trackers_bounded` and M22 are present.

**LOW**
- §2.1: the `mcp_gen` ordering isn't stated (the N1 class for the MCP map). If it's bumped before the insert, a
  reader can cache the new gen with the old map, and that turn's MCP secret goes unredacted. Fix: bump inside the
  map's Mutex after the change, read the gen before the map, and add an MCP case to the gen test.
- §2.1 / §3: `v1_secret_max_len` has one caller, `v1_events.rs:144`. K2 deletes that caller (no consumer holds), so
  the function becomes dead. The `clippy -D warnings` gate would catch it. Say "K2 deletes it"; don't migrate it.
- §2.2 Bounds: a `WsDraft` entry (`last_n`, `dropped_upto`) has no current part, so it can't mark "the current part"
  at `draft_reset` or saved text. Add `part` (still fixed size).
- §7: the SW2 plan still says "K doesn't edit mcp.rs" (now l.775, not 741), and its A3 row (l.758) lists K as
  disjoint. Its own map l.71 claims the fix. The handoff is still open. Also, step 3 names only S3, but S6 also
  edits mcp.rs and app.rs (step 5 covers it generically).
- Nits: §4 "caches gen 0, empty" isn't true in a shared test binary (`VALUES` only grows under `cfg(test)`, and other
  tests bump the gen), so assert on a unique secret. In the ledger row, `append_text`'s `create(true)` differs from
  today's open without `create`. It's harmless behind `is_file`; note it.

### K1 core: builder notes for the reviewer (2026-12-12, branch scrub-k)

Scope: plan §3 K1 row, plus the approved "K1 deviations" in plan §10 (`append_text` moved to K3; `Hub::with_secrets` /
`secrets()` / the redact calls in `emit` and `broadcast` in K1).

**Failing test first.** With the code in place but no `VAULT_GEN` bump in `refresh_values`, three tests failed:
`snapshot_before_load_then_load_redacts`, `mutator_refresh_bumps_generation`, `vault_delegate_unchanged` (the cached
snapshot went stale). After adding the bump, all of them pass.

**Wiring audit** (each new item: its production caller, and the test that proves it):

| Item | Caller (file:line) | Proving test |
|---|---|---|
| `mod scrub;` | `main.rs:47` | all `scrub::tests::*` |
| `Secrets::new(Global, Some(token))` | `app.rs:546` (App::new; same `Arc` → `app.secrets` and the hub) | `thread_named_token_keeps_api_token` |
| `Hub::with_secrets` | `app.rs:547`; `Hub::new` (cfg(test)) → `events.rs:73` | `thread_named_token_keeps_api_token`, `snapshot_before_load_then_load_redacts` |
| `Hub::secrets()` | `v1_app.rs:310` (`v1_secret_max_len`), `:316` (`v1_scrub`) | `redact_matches_v1_scrub`, `mcp_secret_dropped_at_turn_end` |
| `emit`/`broadcast` use the hub's set | `events.rs` emit, broadcast | `thread_named_token_keeps_api_token` (bus + transcript) |
| `Secrets::mcp_set` | `app.rs:2634` (`mcp_secret`) | `replaced_mcp_secret_drops_old`, `mcp_gen_after_store` |
| `Secrets::mcp_drop` | `app.rs:2623` (`mcp_turn_end`) | `mcp_secret_dropped_at_turn_end` |
| `Secrets::mcp_ok` | `app.rs:2639` (`mcp_secret_ok`, used by `web.rs:286`) | `mcp_ok_constant_time_and_one_source` |
| `Secrets::global_vault_only` | `vault.rs:53, 59, 65, 72` (the 4 delegates), `events.rs:73` | `vault_delegate_unchanged` |
| `Secrets::clip` / `line` | `vault.rs:59, 65` | `clip_cuts_after_redacting_at_every_point` |
| `Secrets::max_len` | `vault.rs:72`, `v1_app.rs:310` | `hold_is_longest_minus_one`, `extras_floor_16` |
| `Secrets::snapshot` | `redact` / `max_len` (`scrub.rs`) | `poisoned_set_hides_text`, `mcp_gen_after_store` |
| `VAULT_GEN` bump | `vault.rs` `refresh_values` (under the `VALUES` write lock) | `snapshot_before_load_then_load_redacts`, `mutator_refresh_bumps_generation` |
| `StreamScrub` | `events.rs:408` `pub use … as TurnScrub` → `web.rs:206/256`, `v1_events.rs:137` | `stream_scrub_*` (moved), ws_tests, v1 stream tests |
| `App.mcp_secrets` removed | n/a | `mcp_ok_constant_time_and_one_source` (source check) |

**Mutations run by the builder** (each applied alone, then the named tests run, then reverted):

| # | Mutation | Failed |
|---|---|---|
| M2 | `max_len` one short (= hold max_len − 2) | `hold_is_longest_minus_one` |
| M3 | `clip` cuts the raw text (no redact first) | `clip_cuts_after_redacting_at_every_point` |
| M10 | poisoned snapshot passes the text through | `poisoned_set_hides_text` |
| M17 | `mcp_drop` removed from `mcp_turn_end` | `mcp_secret_dropped_at_turn_end` |
| M18 | `VAULT_GEN` bump removed from `refresh_values` | `snapshot_before_load_then_load_redacts`, `mutator_refresh_bumps_generation` |
| M21 | API token stored as `mcp["token"]` | `thread_named_token_keeps_api_token` |
| Mgen | `mcp_gen` bumped before the store, outside the lock | `mcp_gen_after_store` (lockstep, 20k rounds; an earlier version of the test hung under this mutation, and was fixed so it fails cleanly) |

Out of K1 (they are K2/K3/K4 mutations): M1, M4–M9, M11–M16, M19, M20, M22. M6 is K2 (the producer sink).

Clippy: `cargo clippy --all-targets -- -D warnings` already fails at the base with ~75 errors in other files. Its one
new hit in K1 files (`scrub.rs` `unnecessary_sort_by`) is fixed. The `vault.rs:9-11` doc-list lints predate this branch.
- 2026-12-12 | review-scrub-k1 | f9ba89c | PASS-WITH-NITS | 0 HIGH/0 MED/3 LOW. StreamScrub/clip moves byte-identical; gen-before-data in snapshot, VAULT_GEN bump under VALUES write lock, mcp_gen bump after store under the map lock; fails closed (HIDDEN, max_len 0). cargo test -q 1335 pass + 20 named K1 tests. Reviewer mutations, all caught, files restored (blob hashes = f9ba89c): gen-before-store outside lock -> mcp_gen_after_store (fails in 0.5s, no hang); poison passes text -> poisoned_set_hides_text; no VAULT_GEN bump -> snapshot_before_load_then_load_redacts, mutator_refresh_bumps_generation, vault_delegate_unchanged; emit uses vault-only redact -> thread_named_token_keeps_api_token; mcp_drop without gen bump -> mcp_secret_dropped_at_turn_end; no longest-first sort -> redact_matches_v1_scrub. LOW: scrub.rs:39 vault pats run before extras (as old v1_scrub), so a vault value inside the token/an MCP secret would split it, now also on the bus: consider union longest-first in K2; scrub/tests.rs:227-253 done only set on the happy path (use a drop guard so a main-loop panic can't spin forever); events.rs:408 TurnScrub alias: K2 should rename callers and drop it.
### K2 bus sink: builder notes for the reviewer (2026-12-12, branch scrub-k, on top of f9ba89c)
Scope: plan §3 K2 row and §2.2, plus the review-scrub-k1 LOWs and the approved K2 deviations (plan §10 "K2 deviations"
on scrub-k: 3 rewritten v1 unit tests, `broadcast` refuses deltas with 2 v1_stream_tests rewritten, part stored at
the first delta, one `GapTrack` type, the K1 LOWs).
**Producer (events.rs).** `tx` is private, behind `Hub::subscribe()` (`:106`); the test-only `receiver_count` and
`inject_raw_for_test` replace the raw uses in ws_tests. Hub field `stream: Mutex<StreamScrub>` (`:46`). In
`translate`, a delta with a running turn goes through `stream_push` (`:130`, hold = the hub set's max_len − 1,
redacted with the hub set; a poisoned lock drops the delta) and on the bus via the private `send` (`:256`). A delta
with no running turn is never sent. `turn_end` (`:237`) sends the held text as `{kind:delta,…,flush:true}`,
then `turn_ended`. `broadcast` (`:249`) refuses `kind:"delta"`. Producer notes go to orchestrator.log as
`hub stream: …`. `translate` stores part 1 at the first delta (`:357`).
**Production callers of `broadcast` sending `kind:"delta"`:** grep of `"kind": "delta"` in non-test src: only
`events.rs` `turn_end` (flush) and `translate` (delta), both now on the private `send`. `api/v1_events.rs:305` is a
test calling `visible()` directly. The `web.rs` flush reshape is consumer output, not a bus send. Nothing else breaks.
**Consumers.** `/ws` (`web.rs:208` `ws_lines(track, line)`, pump `:256-271`) and v1 (`api/v1_events.rs:131` `v1_line`,
loop `:236-279`) redact nothing; both use `scrub::GapTrack` (`scrub.rs:436`): gap rule, part-based draft mark,
flush only when tracked and `n == last+1` (and, on /ws, its part not dropped), LRU 64. `DeltaScrub` and
`v1_secret_max_len` are deleted. The 28 `.tx.subscribe()` / `receiver_count` / raw-send test lines are the
one-line edits from §2.2.
**Three rewritten v1 unit tests (old call → new path; asserts kept):**
| Test | Old | New |
| `a_secret_split_across_deltas_is_redacted` | `DeltaScrub::push(app, ws, "orchestrator", "t-1", 1, n, part)` ×2 + `flush`, concatenated | `hub.turn_start` + `translate(cli_delta)` ×2 + `turn_end` → bus → `v1_line`; same splits; same asserts (flush n = 3 if present, no half of the token, text == "before [redacted] after"); adds an n = 1, 2, (3) sequence check |
| `after_a_lag_open_turns_send_nothing_more` | `push` n1 → `Some("")`; `lagged`; `push` n2 → None; `flush` → None; new turn `push` → `Some("")`; `flush` → `(1, 2, "new turn")` | the same steps through the hub and `v1_line` with `GapTrack::lagged()`: n1 → `[(1,1,"")]`; after the lag no delta, no flush (and `turn_ended` still out); t-2 → `[(1,1,"")]`, then the flush `[(1,2,"new turn")]` |
| `deltas_carry_their_part_and_n_keeps_rising` (second half) | `push` part 1 n1, part 2 n2, `flush` | `message_start`, delta, `message_start`, delta, `turn_end` through the hub and `v1_line`; same asserts (no token piece, part 2 + tail has no "first", (lp, ln) == (2, 3), ends with " second") |
**Two rewritten v1_stream_tests** (the raw-delta `delta()` helper is gone; `broadcast` would refuse it): the turn
cap (65 known threads, one turn each, through the producer) and the joined/gap test (joined = the stream opened after
n = 1; gap = the stream lagged on a one-thread runtime). Same asserts.
**New tests** (`src/scrub/sink_tests.rs` unless noted): `secret_split_never_on_bus` (every char boundary over 2 and 3
deltas, sampled 4; ASCII, non-ASCII, quote+backslash, API token, MCP secret, across a part boundary);
`no_turn_delta_never_broadcast`; `flush_before_turn_ended`; `lagging_subscriber_gets_gaps_not_secrets`;
`trackers_bounded`; `union_hold_chunking_only`; goldens against 2680a21's consumers (copied as `old_ws_lines` /
`old_v1_line`, fed 2680a21's bus lines): `ws_golden_{deltas,no_turn_delta,draft_reset_no_ghost,saved_text_then_end,interrupted,lag}`,
`v1_golden_{deltas,no_turn_delta,draft_reset,saved_text_then_end,interrupted,lag}` (union set);
`gap_{joined_mid_turn,lag_then_end,gapped_turn,evicted_turn}_no_flush`, `gap_v1_grant_lost_mid_turn_no_flush`;
requested: `secret_across_draft_reset_never_in_clear_and_held_tail_not_sent` (every split of the token across a
`message_start`, on bus, /ws and v1: the first delta ≤ a prefix of "PREHELD ", everything after the reset exactly
"[redacted] post"), `broadcast_refuses_a_delta`, `ws_golden_delta_first_then_new_message` (identical but the
`part` value), `v1_delta_first_then_new_message_is_part_2` (the pinned v1 deviation); K1 LOW:
`scrub::tests::vault_value_inside_the_token_is_redacted_whole`.
**Mutations (each applied alone, named tests run, file restored):**
| Mutation | Failed |
|---|---|
| M1 producer sends the raw delta | `secret_split_never_on_bus`, ws `a_secret_split_across_two_or_three_deltas_is_redacted`, v1 `a_secret_split_across_deltas_is_redacted`, `after_a_lag_open_turns_send_nothing_more`, `deltas_carry_their_part_and_n_keeps_rising` (all 3 rewritten tests) |
| Requested: v1 per-line redaction removed (`frame()` without `v1_scrub`) | **none** of the 3 rewritten tests, nor `api::v1_stream_tests::` (12 pass). By design: `v1_line` never redacted; the producer did. M1 is the mutation that removes the redaction these tests rely on |
| M4 no flush at turn_end | `flush_before_turn_ended`, `v1_golden_interrupted` |
| M5 flush after turn_ended | `flush_before_turn_ended` |
| M6 producer scrubs with the vault only (no token/MCP) | `secret_split_never_on_bus` |
| M15 producer flushes held text at message_start | `secret_across_draft_reset_…`, `ws_golden_draft_reset_no_ghost`, ws `a_new_draft_drops_the_old_tail_…` |
| M16 no-turn delta broadcast | `no_turn_delta_never_broadcast` (`ws_golden_no_turn_delta` passes: /ws drops a delta without turn_id, as at 2680a21) |
| M19 /ws forwards a dropped part's flush | `ws_golden_saved_text_then_end`, `ws_golden_draft_reset_no_ghost`, ws `after_the_saved_text_the_held_tail_is_not_sent` |
| M20 flush forwarded without the gap rule | `gap_joined_mid_turn`, `gap_lag_then_end`, `gap_gapped_turn`, `gap_v1_grant_lost_mid_turn` (`gap_evicted_turn` passes: the producer evicted the turn too, so no flush reaches the feeds) |
| M22a GapTrack cap removed / M22b StreamScrub cap removed | `trackers_bounded` / `trackers_bounded` |
| (A) part not stored at the first delta | `secret_across_draft_reset_…`, ws `a_new_draft_drops_the_old_tail_…` |
| (B) broadcast's delta refusal removed | `broadcast_refuses_a_delta` |
| K1 LOW a: union not sorted longest-first | `vault_value_inside_the_token_is_redacted_whole`, `redact_matches_v1_scrub` |
M13, M14 and M14b are K4's scans.
**Clippy:** the 3 new hits in K2 files (`scrub/tests.rs:11` sort_by, 2 complex types in sink_tests) are fixed. The
remaining hits in touched files (`events.rs` translate `map_or`, `web.rs` 298/593/763) predate K2.
- 2026-12-12 | review-scrub-k2 | f9ba89c..c33cbed | FIX-REQUIRED | 0 HIGH/2 MED/2 LOW (Opus 5.5 high, fresh). No raw-text path found: every bus send goes through Hub::send/emit (redacted), tx private, inject_raw cfg(test), broadcast refuses delta, feed_events business-only, held tails dropped at new turn/lag/abort, translate/turn_end races fail closed at the consumer gap rule; test (A) meets its conditions. cargo test -q: 1363 pass + 27 in the other binaries. MED scrub.rs:332,387,408 + vault.rs:71: K2 left StreamScrub::push/draft_reset/lagged and vault::max_len unused in production (rustc dead_code warnings in the plain build; clippy --all-targets -D warnings errors on both): delete them and move their tests to push_part / Secrets::max_len. MED api/v1_events.rs:183: v1_scrub in frame() is not dead (it is v1 egress redaction, and it catches a secret added while a line waits in the bus queue): keep it, but pin it with a test (a line sent, then a vault value set, then frame redacts it). Mutation R7 removing it survives 143 v1 tests. LOW events.rs:128: the poison doc says "until a new turn", but a poisoned std Mutex drops every later delta for the hub lifetime (fails closed; fix the doc). LOW events.rs:237: the turn-end re-scrub is unpinned (R4 survives). Reviewer mutations, files restored byte-identical (sha256): R1 hold=0 -> 31 fail incl. secret_split_never_on_bus; R2 GapTrack ignores gaps -> 10 incl. gap_joined_mid_turn_no_flush, gap_gapped_turn_no_flush, ws_golden_lag; R3 mark_dropped no-op -> ws_golden_draft_reset_no_ghost, ws_golden_saved_text_then_end, after_the_saved_text_the_held_tail_is_not_sent; R5 send unredacted -> thread_named_token_keeps_api_token, app_secrets_are_redacted_and_no_workspace_reads_them; R6 no ctx at part change -> 6 incl. secret_across_draft_reset_never_in_clear_and_held_tail_not_sent; R4 end without re-scrub -> none; R7 frame without v1_scrub -> none.
- 2026-12-12 | rereview-scrub-k2 | c33cbed..7269b27 | PASS-WITH-NITS | Opus 5.5 fresh, diff-only. All 4 K2 findings fixed: StreamScrub::push/draft_reset/lagged + vault::max_len deleted (plain build 0 warnings; no dead_code in clippy --all-targets), callers moved to push_part/Secrets::max_len, goldens use test-local old_draft_reset/old_lagged (match 2680a21 for ws ""); frame v1_scrub kept + pinned; poison doc now true (lock().ok() None -> no flush, turn_ended still sent); turn_end re-scrub pinned. No cheating (no #[ignore]/#[allow]/weakened asserts). Named tests 1 passed each by exact name. Mutations, files restored (git diff empty): M1 frame without v1_scrub -> frame_redacts_a_secret_added_while_the_line_was_queued FAILS (:362); M2 turn_end end scrub identity -> turn_end_rescrubs_held_text_for_a_secret_added_after_the_last_delta FAILS (:827 leak). LOW v1_events.rs:338: new clippy await_holding_lock (SERIAL std guard held across serve().await); same pattern pre-exists in 5 other test files, harmless per-test runtime.
- 2026-12-12 | review-scrub-k3 | d8b728e,107133f | PASS-WITH-NITS | Opus HIGH. 5 sinks via append_text, golden green, fail-closed (HIDDEN), ledger books only on Ok (single path app.rs:4283-4291, no double-book). Merge ok (both app_keys tests kept, hub.subscribe). Mutations by reviewer: M7 fails log_line/brain/ledger/fake_notify/append_text tests (task test stays green, as builder said); M7b fails task_log_redacts_each_line; Host-guard (ends_with ":port") fails legacy_guard_loopback_and_token. Audit: 13 rows checked, no vault value in any reply. LOW: tasks.rs:322 log_line pre-redact unpinned (M7b on log_line only stays green); app.rs:4290 scrubber-down ledger row = HIDDEN yet booked; audit /api/money row overstates (totals per line, no thread names).
- 2026-12-12 | review-scrub-k4a | 401f0c5,e6c3981 | FIX-REQUIRED | Mutations fail as required (re-run by reviewer): 401f0c5 redact removed, M11 4th caller, M12 redact removed (both tests), M13 pub tx, M14 new Event site; full suite 1494 passed. MED guard_tests.rs:83 unlisted_and_stale ignores counts: a copy of a listed line (Event::default().event(name).data(data)) in a new web.rs fn passes (planted, passed). MED guard_tests.rs:134 audit_callers keys on "audit_append(": `use crate::queue::audit_append as x; x(..)` in app.rs passes (planted, passed); flag any audit_append token outside the def. LOW vault.rs:730 code_lines (pre-existing, K4b fix planned): one-line #[cfg(test)] item hides following code to the next same-indent } (planted hidden caller passed). LOW guard_tests.rs:67 socket.send(raw.into())/Message::from not scanned (read only, spec residual, list in §9). No ignore/allow/weakened asserts; no dup code (code_lines/rs_files reused).
- 2026-12-12 | rereview-scrub-k4a | 6dc82bf | PASS-WITH-NITS | Diff-only. All 4 K4a findings handled (vault.rs:730 left for K4b as planned). guard_tests.rs:85 counts copies per (file,line) both ways; :170 flags any audit_append mention outside the queue.rs def; :74 scans every .send/.feed/send_all/start_send in WebSocket files + any Message::; new SITES entry web.rs:277 is the /ws Message::Close match arm (receives, sends nothing): correct. Reviewer plants, each reverted (git status clean): 2nd copy of a listed Event line in web.rs -> sse_and_ws_sites_exact FAILS; socket.send(raw.into()) in web.rs -> FAILS; use crate::queue::audit_append as x + call in app.rs -> audit_append_callers FAILS. 12 guard tests pass by name; full suite 1497 passed. No ignore/allow. LOW guard_tests.rs:74: the WS trigger is the word WebSocket in the file, so a generic helper elsewhere (S: SinkExt<axum::extract::ws::Message>, s.send(raw.into())) passes (planted in app.rs, passed); also trigger on ws::Message / a Message import, or list in plan §9.
- 2026-12-12 | review-scrub-k4b | 6dc82bf..a8b6f40 | FIX-REQUIRED | Diff-only, Opus 5.5 fresh. Good: every Task/SubtaskFile text field + update status log go through clean_line (redact then one_line), block() redacts first; K4a ws gap closed (ws::Message/extract::ws trigger); handoff git rm; 92 cut + 69 writer rows exact, counted per copy, each with a reason; no ignore/allow (the one #[allow] is inside a test string). Reviewer mutations, each reverted (git status clean): G1 redact after flatten in clean_line -> shape_before_redact, task_log_redacts_each_line, normalize_redacts_every_field_before_flattening, task_file_and_log_redact_before_flattening, task_log_line_redacts_before_one_line FAIL; G5 substring allowlist -> the_allowlist_matches_exact_lines FAILS; G7 generic SinkExt<ws::Message> helper in app.rs -> sse_and_ws_sites_exact FAILS. Full suite 1507 passed (one earlier scrub:: run showed 2 unexplained failures, 7 reruns clean). Clippy --all-targets: nothing in changed lines. MED cut_scan_tests.rs:58: a multi-line #[cfg(test)] item closing with "};" (planted const X = {..}; in app.rs) runs on to the next bare } and hid a following audit_append caller (audit_append_callers passed); contradicts the doc at :34 ("never toward hiding"); accept "};"/"}," or stop at the first closer at that indent. MED cut_scan_tests.rs:92 (deviation a): only a space fill is allowed, so a comma fill {t:,<3.40} (a real 40-char cut) is skipped as "not a format spec" (planted, every_cut passed; control {t:<3.40} fails); treat any one char before <^> as fill. LOW cut_scan_tests.rs:22 (deviation b): a one-line cfg(test) item with "{" in a string hides code to the next } (planted, passed); documented in plan §9.8, acceptable, or strip string literals before counting. D:\orch-target-scrub-k4b NOT deleted: guard S3 blocked rm -rf.
- 2026-12-12 | rereview-scrub-k4b | c9624d0 | PASS-WITH-NITS | Diff-only (cut_scan_tests.rs). Both MEDs fixed: code_lines stops at }/};/}, at the attribute indent; any one fill char before <^> is stripped. Reviewer re-plants, each reverted (git status clean): cfg(test) const {..}; + hidden audit_append caller in app.rs -> audit_append_callers FAILS; {t:,<3.40} in app.rs -> every_cut_in_src_is_redact_clip_or_allowlisted FAILS. Mutations: closers back to } only -> cfg_test_items_closing_with_semicolon_or_comma_hide_only_themselves FAILS; space-only fill -> the_scan_sees_precision_after_any_fill FAILS; own: drop "}," closer -> same cfg test FAILS; own: drop ^ from the align set SURVIVES (the ^ case uses fill *, which needs no stripping). scrub:: 75 passed. "." fill: no {x:.<..} spec in non-test src, every_cut has no new/stale rows. LOW cut_scan_tests.rs:372: use a comma fill with ^ (e.g. {t:,^8.40}) so the ^ arm is pinned.
- 2026-12-12 | review-scrub-merge | aee1066,1cc4694 | PASS | Diff-only. Merge of main 4189570 is clean: git show --cc empty (no hand-resolved hunks); numstat of K side (c923494..1cc4694 vs 4189570..aee1066) and main side (c923494..4189570 vs 1cc4694..aee1066) identical, so no lost hunks in the 4 shared files (app.rs, brain.rs, main.rs, mcp.rs). Guard files untouched by main; new main code (workspaces.rs, brain_policy.rs, brain_agent.rs) adds no unlisted write/cut/send/audit site (guards green) and redacts before trim. 1cc4694 mutation (drop ^ from the align set) -> the_scan_sees_precision_after_any_fill FAILS, restored, passes by name. cargo test -q once: 1538 passed + 34 in small binaries, 0 failed; imagegen kill-tree tests did not flake this run.
- 2026-12-12 | coverage-085 | 401f0c5 e6c3981 | PASS-WITH-NITS | Opus 5.5 fresh, coverage only. review-scrub-k4a FIX-REQUIRED on both; all 4 findings handled in 6dc82bf (rereview-scrub-k4a PASS-WITH-NITS); both ancestors of 6dc82bf.
- 2026-12-12 | coverage-085 | a8b6f40 | PASS-WITH-NITS | Opus 5.5 fresh, coverage only. review-scrub-k4b FIX-REQUIRED on 6dc82bf..a8b6f40; both MEDs fixed in c9624d0 (rereview-scrub-k4b PASS-WITH-NITS); ancestor of c9624d0.
