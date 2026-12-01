# Review log: scrub (private-app mentions)

- 2026-12-01 | scrub-atlas | 78eb344 | FIX-REQUIRED | 1 HIGH, 2 MED, 4 LOW (Opus 5.5 medium, fresh)

### scrub-atlas: 78eb344 (36 files, diff vs main db9bd9c): FIX-REQUIRED, 1 HIGH, 2 MED, 4 LOW

Evidence: `cargo build` ok; `cargo test -q` 407 passed, 0 failed, 8 ignored; `node --check ui/app.js` ok;
`python -I docs/guard-proposal/test_orch_guard.py` 257/257 ok. Wire literals checked against db9bd9c:
`PREFIX = "atlas-orch/v1"` (src/phone.rs:19), the `atlas-mobile/v1|approval|…` and `atlas-mobile/v1|pair|x|y|z`
test inputs (src/phone.rs:420, 461) unchanged (one occurrence each, before and after). Every other Rust/JS hunk is a
comment, a UI/error string, a test name or a test-fixture value (lessons fixture `atlas`→`arbor`, `ATLAS-BOX`→`SITE-BOX`,
both sides of each assert renamed). docs/api-vectors.json: only the `"about"` prose line changed, regenerated from
src/api/vectors.rs:138 so the vector test still matches; no signing string or signature changed. `git grep -il atlas`:
only src/phone.rs, docs/api-vectors.json, docs/local-ai-design.md, docs/local-ai/** (as intended). Moved docs:
both moved files in the private-docs folder outside the repo are identical to db9bd9c apart from CRLF line
endings (md5 matches after stripping \r; same line counts). phone-client-protocol.md keeps all headings and § numbers
(only the titles of §0, §1, §15 reworded); v1b2_limits_tests.rs include_str! passes. Added lines: no name/email/PC
name/hardware.

HIGH docs/guard-proposal/orch_guard.py:65 — this file is not just a proposal: .claude/settings.json:7 runs it as the
  live PreToolUse hook (`${CLAUDE_PROJECT_DIR}/docs/guard-proposal/orch_guard.py`; it fired during this review).
  `PROTECTED_WS` changed `d:\dev\atlas` → `d:\dev\privateapp`, so once merged, S2 no longer blocks using the real
  private workspace as a workspace (checked: the list now holds only dock and privateapp). Behaviour change.
  — Fix: keep the default list generic (e.g. agent-business only, or empty) and read extra protected paths from a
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
LOW (pre-existing, not this commit) docs/local-ai/custom-llamacpp-plan.md:7 describes one PC's hardware (RX 9070 XT,
  64 GB) and setup-playbook.md:63, 133, 139 / local-ai-design.md:51 use it as the example; no DESKTOP-/user-name hits.
  Dock and agent-business are still named (playbook, guard) — out of this brief, for the orchestrator to decide.
  The private-docs folder is not a git repo (single copy; consider a backup).
