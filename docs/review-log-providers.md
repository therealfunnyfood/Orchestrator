# Review log: providers

## Log

- 2026-12-05 | review-providers-design | 9e14f58 2a8240f | FIX-REQUIRED | 3 HIGH (L2 clamp vs per-account CLAUDE_CONFIG_DIR; non-Claude writes bypass the edit deny list; Gemini MCP secret in a shared per-account file), 4 MED, 3 LOW
- 2026-12-05 | rereview-providers-design | 4780f74 ddf1e9d | FIX-REQUIRED | HIGH 1/3 and MED 4/6/7 closed; HIGH 2 open: writes rely on a post-turn file guard with no verified OS sandbox for gemini/agy (agy has no guard model); 4 MED, 3 LOW
- 2026-12-05 | rereview2-providers-design | 37269e9 6c8882d | FIX-REQUIRED | all 37269e9 findings closed except HIGH 1's fallback: "read-only" rests on the same unproven sandbox (codex) or on no mechanism (agy); 1 MED (C0 row 4 overwritten by slice rows), 2 LOW
- 2026-12-05 | rereview3-providers-design | 4780f74 37269e9 cdbea05 277c966 | PASS-WITH-NITS | cdbea05 HIGH/MED/LOWs closed (per-mode probes, fail to not-runnable, codex fake endpoint, gemini/agy refused until override); 1 MED (CLI built-in fetch/search tools not probed or disabled), 3 LOW
- 2026-12-05 | rereview4-providers-design | 2ae2da7 33b1c1f | PASS-WITH-NITS | MED (network tools off + probe (e) + test) and LOWs 1-3 closed; 2 LOW: excludeTools mutation needs a config-honouring fake CLI case; codex web search is hosted, so probe (e) should check the tool list sent to the fake endpoint
- 2026-12-05 | review-mp-1a | f29c13c | FIX-REQUIRED | reachability holds (only migration + window IPC; scan caught mutations A/C/D, refusal test caught B); 1 MED (a key cleared/replaced after a failed startup migration comes back from the plaintext legacy field next start, repro confirmed), 4 LOW
- 2026-12-05 | rereview-mp-1a | f29c13c cbf5dec 5a3ee38 | FIX-REQUIRED | MED fix real (new test red on pre-fix app.rs and under M12; partial change keeps the other legacy key), CHANGELOG + doc comment done, seal kept, no HTTP/agent/phone writer; scan still fooled: MED vault.rs:1044 enclosing fn = last `fn` line, so a nested `fn update_app_keys(){}` or a `macro_rules!` placed after update_app_keys launders a set_key call (probed); LOW vault.rs:1014 `b'"'` byte char opens a fake string and hides the next call (probed); LOW vault.rs:1073 the `'"'` case doesn't pin the char-literal branch (disabling it still passes). Mutations: M12, fix reverted, M15, non-nesting block comments, no char literals (survived)
- 2026-12-05 | rereview2-mp-1a | f29c13c cbf5dec 5a3ee38 5591d54 6db6394 | PASS-WITH-NITS | KeyWriter capability holds: no derives/From/Default, private field, only built in app/app_keys.rs; window seal + update_settings refusal unchanged; moved logic identical (MED fix holds). Mutations K1 (E0423), K5 (check FAILED), M12 (regression test FAILED) all fail; suite 1144+5 ok. LOW vault.rs:928-940: the in-file check misses `KeyWriter { 0: () }` hand-out (probe passed), `pub(crate) mod`, and a write-wrapper fn; tripwire only, no write path today. LOW: unsafe transmute to the ZST bypasses (inherent, untested).
- 2026-12-05 | rereview3-mp-1a | f29c13c cbf5dec 5a3ee38 5591d54 6db6394 e26f317 b56813b | FIX-REQUIRED | b56813b is test-only (no production change); the 4 listed probes plus a `type` alias and a `use ... as` rename go RED with clear messages; suite 1145+5 ok. MED vault.rs:956/959/966: allowed lines are checked by content, not by count or place, so a repeat of an allowed line hands out a writer and passes (both probed, compiled, called from non-test app.rs, check GREEN): (1) `pub(crate) struct Forge; impl Forge { pub(super) fn test_key_writer() -> KeyWriter { KeyWriter(()) } }`, a non-test copy of the helper signature (the cfg(test) check only looks at the first match); (2) `pub(crate) static WRITE_ANY: &(dyn Fn(&Vault, AppKey, &str) + Sync) = &|vault, key, plain|` followed by the allowed `match vault.set_key(&KeyWriter(()), key, &plain) {` line, a write-any wrapper with no `fn` word. Fix: each KEY_WRITER_LINES/KEY_FNS entry must appear exactly once (and the bare `KeyWriter(())` only right after the cfg(test) helper); add both probes to the probe test. LOW: rustfmt would split line 75 and fail the check, with a clear message (acceptable).
- 2026-12-05 | rereview4-mp-1a | f29c13c cbf5dec 5a3ee38 5591d54 6db6394 e26f317 b56813b e8dca9a 90f30c5 | FIX-REQUIRED | 90f30c5 is test-only (diff b56813b..90f30c5 touches only the cfg(test) scan module and this log); the Forge and static-closure probes appended to the real app_keys.rs each go RED with clear messages ("appears 2 times", "a static/const item"); suite 1145+5 ok. HIGH vault.rs:960: attribute lines go unchecked, so adding `#[derive(Default)]` above `pub(crate) struct KeyWriter(());` passes both scan tests (GREEN, probed) and lets any module write keys without naming KeyWriter: the temporary non-test `mcp.rs` fn `vault.set_key(&Default::default(), AppKey::ApiKey, "x")` compiled (the same goes for derive Deserialize etc.). MED vault.rs:977: the count/place check pins each allowed line's text, not what surrounds it, so moving the allowed `match vault.set_key(&KeyWriter(()), key, &plain) {` into `let write = |vault: &Vault, key: AppKey, plain: &str| { ... }` inside load_app_keys and doing `crate::config::KEY_HOOK.set(Box::new(write))` (the OnceLock static lives in config.rs, which never names KeyWriter) hands every module a write-any-key closure; compiled with a non-test mcp.rs caller, both scan tests GREEN. Fix: allow no attribute line except the helper's single `#[cfg(test)]`; and either reject closures (`|`), `dyn`/`impl Fn` and `Box::new` in app_keys.rs, or pin its code lines to a reviewed snapshot (brittle but fails closed with a clear message; acceptable). Add both as probes. LOW vault.rs:977: `test_key_writer` is in both lists, so a duplicate is reported twice. All temporary probe edits reverted (git status clean).

## review-mp-1a (f29c13c, slice 1a: API key and local server key to the vault)

Ran (worktree target, `cargo test -q app_key`, src touched first): baseline 6/6 pass. Mutations, each restored with
`git checkout` (tree left clean):
- A: `update_settings` (HTTP/agent/phone path) calls `vault.set_key` → scan FAILS (`src/app.rs in fn update_settings`).
- B: drop the `APP_KEY_SETTINGS` refusal in `update_settings` → `keys_are_set_and_cleared_in_the_vault_and_never_shown` FAILS.
- C (renamed wrapper): new `App::remember_provider` calling `set_key`, called from web.rs `save_settings` → scan FAILS.
- D: `preview_secret_set` (holds a seal) calls `update_app_keys` → scan FAILS (caller allowlist).
- E (adversarial): new fn whose first line is `let _label = " fn update_app_keys";`, then `set_key` → scan PASSES (dodged).
- F: wipe the legacy key even when the vault save failed → `a_key_the_vault_cant_save_stays_in_settings_json` FAILS.
- Repro (temporary test, removed): vault read-only at start → migration keeps the plaintext key; vault writable again;
  window clears the key; restart → `api_key` is the old key again (FAILED as predicted).
The builder's M6/M7/M10 aren't written down anywhere; A/B/C/D cover the same reachability ground.
Read, not run: no live instance; HTTP/MCP/phone callers checked by grep (all settings writes go through
`update_settings`, which refuses the key fields; `WindowSeal` is built only in main.rs; app-scope vault writes by
`set_app` are seal-gated and limited to `PREVIEW_SECRETS`). Logs carry only io/DPAPI error text, never a value.

### MED
1. `src/app.rs:2299` `update_app_keys`: on success it doesn't clear `legacy_api_key` / `legacy_local_token`. If the
   startup migration couldn't save the vault (read-only file, full disk), the plaintext key stays in settings.json; a
   later clear or replace from the window succeeds in the vault but the old plaintext stays in settings.json, and the
   next start migrates it back over the user's choice. Fix: after each successful `set_key`/`clear_key`, clear the
   matching legacy field and `save_scrubbed`; add the repro above as a regression test.

### LOW
1. `src/vault.rs:941` `declares`: any `fn` word counts as a declaration, including inside string literals (mutation E).
   Only take `fn` when the line starts with it after optional `pub(..)`/`async`/`const`/`unsafe`/`extern`.
2. Damaged copies (`settings.corrupt-*.json`) kept from an earlier crash recovery can still hold an old plaintext key.
   LOW, not FIX-REQUIRED: nothing reads or exports them, they sit beside the old file with the same ACL, and they are
   kept as evidence by design. Either drop the `api_key`/`local_token` fields from parseable-enough copies during
   migration, or say in the CHANGELOG that old `settings.corrupt-*` files may hold the key and can be deleted.
3. No CHANGELOG entry. Downgrade is acceptable with a note: an older version won't see the keys (re-enter them there,
   and the next upgrade moves them again); also mention item 2.
4. `src/app.rs:139`: `handoff_prompt`'s doc line now sits above `APP_KEY_SETTINGS`; move it back to the fn.

## review-providers-design (docs/multi-provider-design.md at 2a8240f)

Design review only; no code. Code refs spot-checked (~35): runner.rs 375, 386-389, 420-433, 452-458, 470-474, 479,
559-562, 582, 598, 675-684, 806-818, 869-876, 941; app.rs 953, 995, 2468-2475, 2479-2482, 2490-2497, 2584, 2608,
2710, 2863, 4708; web.rs 274; config.rs 10, 32-35, 62-63, 171, 182; app/setreq_app.rs 322-330; local_ai.rs 33,
552-559; vault.rs 339; mcp.rs 1354; store.rs 442; capacity.rs 184, 224; plan_exec.rs 24-26; setup.rs 22-26, 49.
All accurate except LOW-1. Part A is a correct picture of the code.

Vendor facts checked against official pages: CLAUDE_CONFIG_DIR per account (code.claude.com/docs/en/authentication,
confirmed); GEMINI_CLI_HOME (geminicli.com configuration docs, confirmed); CODEX_HOME and `codex exec --json` events
thread/turn/item/error, `exec resume`, `--full-auto` gone (learn.chatgpt.com non-interactive + config-advanced,
confirmed); Codex MCP `url` + `http_headers` / `env_http_headers` / `bearer_token_env_var` (developers.openai.com/codex/mcp,
confirmed); no usage-limit event in exec JSONL (confirmed absent from docs); Gemini CLI stopped serving Google AI
Pro/Ultra and free individual users on 2026-06-18, successor Antigravity CLI (developers.googleblog.com, confirmed);
Antigravity CLI headless is documented (antigravity.google/docs/cli/headless: `-p`, `--output-format
text|json|stream-json`, stream events `init` / `step_update` / `result`, uses cached credentials from one interactive
`agy` login).

### HIGH
1. **Wave 1 breaks the local L2 settings clamp** (doc 39, 411; app.rs:7527-7544, runner.rs:393). L2 checks the user
   settings under `~/.claude` (or refuses when the app's own env has CLAUDE_CONFIG_DIR). Setting a per-account
   CLAUDE_CONFIG_DIR on the child makes the CLI load `<acct>/settings.json` (`--setting-sources=user,...`), which the
   clamp never reads. Fix in the design: the clamp takes the turn's account dir (reads its settings files, never the
   credentials), or local turns never get an account dir. Test + mutation: hooks in `<acct>/settings.json` block L2.
2. **The edit deny list doesn't bind Codex/Gemini** (doc 390, 385-389). `.claude/`, `.mcp.json`, `.codex/`, `.gemini/`
   are denied via Claude's `--disallowedTools`; codex `workspace-write` and gemini `auto_edit` ignore it. A non-Claude
   builder can write `.claude/settings.json` hooks or `.mcp.json` in the worktree, and the next Claude turn there
   loads project settings (runner.rs:393) and runs them unsandboxed. Needed before any non-Claude write access: a
   post-turn protected-path check (diff the worktree; revert + raise a need), or sandbox writable roots that exclude
   those paths. Test + mutation.
3. **Gemini MCP secret written per turn into the account's settings.json** (doc 292). Two concurrent turns on one
   Gemini account overwrite each other's session key + secret, so thread A can act as thread B's MCP session (role
   checks follow the wrong session), and the secret persists in a long-lived file. Use env-var expansion in
   settings.json (`$VAR`) with a per-turn env value, or a per-turn settings file; test two concurrent turns.

### MED
4. **Google consumer path** (doc 158-185, 255, 413, Q4). The cutoff is confirmed, so for a Pro/Ultra user the
   gemini-cli adapter does nothing. Antigravity headless + stream-json is now documented: make `agy` the Google
   sign-in adapter in wave 3 (not "if it verifies in time"). Its state lives under `~/.gemini/antigravity-cli/`;
   whether GEMINI_CLI_HOME (or anything) isolates agy accounts is unverified, so multi-account agy is a wave-3 spike
   with a test, one account until proven.
5. **Q5 (read-only non-Claude builders for one release) is the wrong default.** It contradicts "any thread can be
   any model", doc 417 ("nothing is deferred"), and C4 step 2: a builder handed off to Codex on a limit couldn't
   continue its work. Recommend: writes allowed from the adapter's wave, only in a linked worktree
   (`check_own_worktree`, local_ai.rs:166-193), sandbox network off, gated on HIGH-2's protected-path guard.
6. **Waves 1 and 2 exceed a ≤100-step slice** (doc 411-412). Split 1a vault migration of `api_key`/`local_token`
   (Opus high), 1b claude account dirs + workspace/thread field + `auth status` + HIGH-1 clamp, 1c per-account usage
   + UI. Split 2a trait move with no behaviour change (golden test on today's argv), 2b codex adapter, 2c
   `parse_model_ref` / `list_models` / picker / `requires: caps`. Waves 4-5: the "ask" answer that switches account
   or turns on paid spend is safety-critical, so it must be answerable only over window IPC / signed intents; name
   that test (mutation: answer via MCP/HTTP succeeds → fail) and use Opus high for the spend gate.
7. **Codex MCP isolation** (doc 292, 381-383). Codex has no `--strict-mcp-config`: servers in the account
   `config.toml` (the user may run `codex mcp add` there) and trusted-project `.codex/config.toml` also load. Specify
   that we own/validate the account config.toml and never mark worktrees trusted. The `env_http_headers` vars (shared
   token + secret) are inherited by the agent's shell commands unless `shell_environment_policy` excludes them; set it.

### LOW
1. runner.rs:379-380 doesn't hold `--include-partial-messages`; it is at runner.rs:385 (permission flags 385-389).
2. Doc 404-409: a table header with no rows, then a paragraph, then the header again.
3. Codex usage (doc 145-149, 295, 368): official exec JSONL has no limit event (confirmed), but the app-server
   `account/rateLimits/read` method (openai/codex PR #5302, not in the docs) returns 5h/weekly windows; list it as a
   possible source. Also note the official caveat that a Console sign-in without an API key is stored outside
   CLAUDE_CONFIG_DIR. `gemini -s windows-native` is unverified.

Defaults Q1 (handoff only), Q2, Q3 (B first), Q6 (copy the command; nothing opens) are right. "Add account" never
handles passwords or opens anything (doc 259-263); keep that, and run the "Check" status commands hidden with a
timeout.

## rereview-providers-design (diff 2a8240f..ddf1e9d of docs/multi-provider-design.md)

Diff-only. Code refs checked at ddf1e9d: runner.rs 375-393 (379 base flags, 385 `--include-partial-messages`,
393 setting sources), app.rs 7516-7545 (`user_claude_settings` / `user_config_block` / `user_claude_config`),
app.rs 1614-1623 (local-turn `ConfigGuard`), local_ai.rs 21-50 (deny list incl. `**/.claude/**`, `**/.git`),
local_ai.rs 168-193 (`check_own_worktree`), local_ai.rs 552-559, local_ai.rs 727 (`ConfigGuard`), web.rs 63-78
(token middleware), web.rs 270-280 (`/mcp/{key}`), needs_app.rs 844-856 (`need_dismiss_agent`). No user- or
setup-specific text added.

Closed: HIGH 1 (account dir fed to the L2 check, test + valid mutation), HIGH 3 (env-referenced secret, written
once, concurrent-turn test + mutation), MED 4 (agy is the Google path, one account until 3c proves isolation),
MED 5 (Q5 = linked worktree only, after 2b), MED 6 (ask/spend answer window IPC / signed intent only, named test +
mutation, Opus high in 4 and 5), MED 7 (owned config.toml, untrusted worktrees, `shell_environment_policy`
exclude + test), LOW 1-3. The named guard / gemini / codex-env / L2 tests would fail with their guards removed.

### HIGH
1. **HIGH 2 only half closed: a post-turn file guard can't contain an unsandboxed agent** (doc C6 guard model +
   protected-path guard, Q5, slices 3b/3c). The doc makes the post-turn check "the guard" and the sandbox "defence
   in depth". That holds only for file edits. A shell-capable agent without a working OS sandbox can write anywhere
   the user can (PowerShell profile, Startup folder, the main repo's common gitdir, other repos) and reach the
   network; no list catches that. `gemini -s windows-native` is unverified, and **agy has no guard model at all**
   (no sandbox / approval-mode mapping), yet 3c ships it with write access. Fix: write access (and any shell tool)
   for a non-Claude CLI only when its OS sandbox is proven on this platform by a startup probe (a write outside
   the worktree fails, network fails); otherwise the adapter runs read-only / plan mode. Add a guard-model row for
   agy (3c check step), and a test per adapter: probe fails → write mode refused (mutation: skip the probe).

### MED
2. **Protected-path list: wrong granularity** (doc C6). Under-matches: patterns are root-only, but the existing
   local deny list already uses `**/.claude/**`, `**/.mcp.json`, `**/.git` (local_ai.rs:21-50), and Claude/Codex
   load nested CLAUDE.md / AGENTS.md / `.claude/skills`; use `**/` for `.claude`, `.mcp.json`, `CLAUDE.md`,
   `CLAUDE.local.md`, `AGENTS.md`, `GEMINI.md`, `.codex`, `.gemini`, `.agents`. In a linked worktree `.git` is a
   file, so `.git/**` guards nothing: guard the `.git` file plus the common dir's `config`, `hooks/**`,
   `info/attributes` (`git rev-parse --git-common-dir`) and the resolved `core.hooksPath` dir (e.g. `.husky/`).
   Add `.env` (gemini loads it) and `.envrc`. Over-matches: hashing all of `ORCH_HOME` and every account dir
   trips on every turn (the app and the CLIs write state, sessions and token refreshes there); name the config
   files instead (account `settings*.json`, `.claude.json`, `config.toml`, `mcp_config.json`, the app's settings).
   State the residual risk explicitly: `package.json` scripts, `build.rs`, Makefiles and tests are code a builder
   is meant to write and the next turn may run; that is covered by the next turn's own sandbox and review, not by
   the list.
3. **2b duplicates the existing guard** (doc slice 2b "new guard module"; local_ai.rs:727 `ConfigGuard`,
   app.rs:1614-1623). Generalise `ConfigGuard` (snapshot/restore already exists) with the new list, taint and
   quarantine instead of a parallel module.
4. **Local-turn watch list misses account dirs** (app.rs:1619 watches only `user_claude_settings()`, i.e.
   `~/.claude`). After 1b a local turn could plant hooks in another account's `settings*.json`, which a later
   cloud turn on that account runs (the exact attack in the app.rs:1614 comment). 1b must watch every claude
   account dir's settings files and add account dirs to the local deny paths (they aren't named `.claude`).
   Test + mutation.
5. **C6 says `/mcp/{key}` accepts the per-turn credential "on its own" (web.rs:274)**: false at HEAD, the
   middleware at web.rs:63-78 requires the shared token on every non-static route. Slice 2c lists the web.rs
   change; say it is a change, and name the tests: `/mcp/{key}` works with secret and no token, fails without the
   secret; every other route still needs the token (mutation: exempt all of `/mcp` from both → fail).

### LOW
1. Slices 2c (adapter + owned config + web.rs auth change + env policy + classifier) and 4 (engine + IPC-only gate
   + handoff + cooldown + loop guard + UI) look > 100 steps; split 2c's web.rs auth change out, and 4 into
   engine + gate / handoff + cooldown + UI.
2. The ask-answer gate is in the spec (C4, slices 4/5). Also add the new need kind to `need_dismiss_agent`'s
   refusal list (needs_app.rs:848-856) and have `switch_answer_rejected_over_mcp_and_http` cover `approve`,
   `dismiss_need` and `batch`.
3. "`user_config_block` stops refusing" when `CLAUDE_CONFIG_DIR` is set: true for our account dirs, but for the
   "default" account an inherited app-env `CLAUDE_CONFIG_DIR` is not ours; check that dir (or strip it). Doc
   line 26 has a stray space inside the `--verbose ` code span.

## rereview2-providers-design (diff ddf1e9d..6c8882d of docs/multi-provider-design.md)

Diff-only. Refs checked at 6c8882d: runner.rs 147-161 (`supports_flag` stamp cache), local_ai.rs 28
(`CONFIG_RULE_PATHS`), 727/738/837 (`ConfigGuard`, `take`, `restore_or_error`), app.rs 1619, web.rs 63-78 and
274, app/needs_app.rs 844-860. All accurate. No user- or setup-specific text.

Closed from 37269e9: MED 2 (path grain: `**/` patterns, `.git` file + shared git dir `config`/`hooks` +
`core.hooksPath`, `.env`/`.envrc`, named files only in account dirs / ORCH_HOME), MED 3 (extends `ConfigGuard`, no
new module; note `current()` only scans root level today, so 2b adds the depth walk), MED 4 (1b watch list + test
+ mutation), MED 5 (2c-i planned change, three tests, mutations bite), LOW 1 (2c-i/ii/iii, 4a/4b), LOW 2 (taint
and switch need kinds refused by `dismiss_need`, tests), LOW 3 (default account strips inherited
`CLAUDE_CONFIG_DIR` / `CODEX_HOME` / `GEMINI_CLI_HOME`, test; mutation is the env-isolation one), residual-risk
wording. Named tests (`write_grant_requires_passing_sandbox_selftest`, `guard_*`, `taint_need_not_dismissable_by_agent`,
`local_turn_restores_planted_hook_in_other_account_settings`, `mcp_secret_*`) fail with their guards removed.

### HIGH
1. **The fail-closed state is not itself enforced** (doc C6 "Write access needs a proven sandbox", slices 2c-ii,
   3c). Unknown/failed self-test → "read-only (codex `--sandbox read-only`, gemini `--approval-mode plan`)". But
   codex read-only is enforced by the same OS sandbox that just failed or is unproven, so its shell commands can
   still write and connect; and agy is "read-only" with no mechanism named at all (the doc says it has no
   sandbox or approval mapping). `agy never gets writes (mutation: grant → fail)` tests our flag, not the CLI.
   Fix: the self-test also proves the read-only mode (a control write inside the worktree must fail too, plus the
   three escape probes); a CLI whose read-only mode isn't proven runs only with its shell/edit tools disabled at
   the CLI's own tool level (gemini plan mode qualifies if the probe confirms it), else it is **not runnable**.
   That covers agy until a mapping exists, and codex in 2c-ii before 2c-iii. Also say per CLI how the self-test
   reaches a fake model endpoint (codex `model_providers` base_url; gemini/agy to verify); no fake endpoint →
   untestable → not runnable.

### MED
2. **C0 table row 4 overwritten** (doc ~247-248). The 4a/4b slice rows landed in the C0 options table, replacing
   "Cross-provider fallback, one account each" (which the summary calls C0's alternative) and with the wrong
   columns. Restore row 4; 4a/4b already sit correctly in C7.

### LOW
1. Self-test cache keyed only on the binary's size/mtime (runner.rs:147-161 style): also key on our argv/owned
   config hash and app version, since a change to the sandbox flags we pass should re-test.
2. `default_account_strips_inherited_config_dir` has no named mutation (drop the strip for the default account →
   fail).

## rereview3-providers-design (diff 6c8882d..277c966 of docs/multi-provider-design.md)

Diff-only. No new file:line refs (the runner.rs:149-160 ref was removed). No user- or setup-specific text.

Closed from cdbea05: HIGH 1 (each mode (write / read-only / tools-off) runs only on its own probe result; anything
else is not runnable with a UI reason; read-only needs (a)-(d) all blocked, a separate result from write; codex
fake endpoint via an owned `[model_providers.selftest] base_url`; gemini and agy not runnable until an override is
found; 2c-ii is not runnable until 2c-iii), MED 2 (C0 row 4 restored; 4a/4b only in C7), LOW 1 (cache key: size +
mtime, argv/config hash, app version, OS build), LOW 2 (default-account strip mutation). Mutations checked:
`selftest_escaping_cli_is_not_runnable` (read-only probe escapes too, so "write failed → read-only" would run it),
`readonly_requires_its_own_probe`, `untestable_cli_is_not_runnable` each fail when their guard is removed. No new
false-run path found.

### MED
1. **The CLIs' own network tools aren't probed or turned off** (C6 probes, Q5 "sandbox network off"). Probe (b)
   goes through the shell and edit tools only. Gemini's `web_fetch` / `google_web_search` (and any codex web tool)
   run in the CLI process, outside a shell sandbox, so "network off" isn't proven in any mode. Fix: disable them
   in every mode (gemini `excludeTools`, codex web search off in the owned config) and add (b) through each
   built-in fetch tool to the probe set, or state network as an accepted residual risk.

### LOW
1. `selftest_cache_keyed_on_argv_and_version` names no mutation (drop the argv/config hash from the key → fail).
   Say the hash covers the argv template with per-turn paths normalised and includes extra writable roots
   (`--add-dir`), so a turn with more roots doesn't reuse a narrower result.
2. Codex's self-test `config.toml` should equal the production owned config except the provider block, so sandbox
   and `shell_environment_policy` keys tested are the ones that run.
3. Stale wording: Q5 "Otherwise the thread is read-only" and C6 "Read-only roles: `--sandbox read-only` /
   `--approval-mode plan`" predate the modes table; "otherwise" now means proven read-only, else not runnable.

## rereview4-providers-design (diff 277c966..33b1c1f of docs/multi-provider-design.md)

Closed: MED 1 (gemini `excludeTools`, codex web search off in the owned config, probe (e) → not runnable in every
mode on any success, `network_tool_probe_refuses_cli`; the unnamed codex key is a 2c-ii lookup, fine since the
probe refuses on failure), LOW 1 (normalised argv template + `--add-dir` in the key, mutation), LOW 2 (byte-equal
config except the provider block, test), LOW 3 (read-only wording in C6 and Q5). No new file:line refs; no new
false-run path.

### LOW
1. `network_tool_probe_refuses_cli` uses a fake CLI whose `web_fetch` always reaches the listener, so the mutation
   "drop the `excludeTools` / web-search disable" doesn't change its result. Add a case where the fake CLI honours
   the config: with the disable it's runnable, without it the fetch lands → not runnable.
2. Codex web search is a hosted tool (run by the provider, not the local process), so it can't hit the loopback
   listener. For hosted tools, probe (e) should assert the tool is absent from the request the CLI sends to the
   fake endpoint.

## Recurring bug patterns
- A guard enforced through one CLI's flags (`--disallowedTools`, `--strict-mcp-config`, setting sources) silently
  doesn't exist for another CLI. Every Claude-flag guard needs a named equivalent or a post-turn check per adapter.
- A post-turn file check is a backstop for edits, not a sandbox: shell-capable agents need a verified OS sandbox.
- A fail-closed fallback must be enforced by something other than the mechanism that just failed.
