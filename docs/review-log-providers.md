# Review log: providers

## Log

- 2026-12-05 | review-providers-design | 9e14f58 2a8240f | FIX-REQUIRED | 3 HIGH (L2 clamp vs per-account CLAUDE_CONFIG_DIR; non-Claude writes bypass the edit deny list; Gemini MCP secret in a shared per-account file), 4 MED, 3 LOW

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

## Recurring bug patterns
- A guard enforced through one CLI's flags (`--disallowedTools`, `--strict-mcp-config`, setting sources) silently
  doesn't exist for another CLI. Every Claude-flag guard needs a named equivalent or a post-turn check per adapter.
