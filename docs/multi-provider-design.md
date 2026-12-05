# Multi-provider threads and multiple accounts: design

Status: design only, no code yet (2026-12-05). Scope: several accounts per service with optional rotation when
one hits its usage limit, a ChatGPT sign-in through Codex CLI, a Gemini sign-in where Google still allows it, and
any thread running any model, local ones included.

**TL;DR.** Add a provider/account layer under the runner. Every account is a vendor CLI with its **own config
dir** (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME`). The user signs in through that CLI's own login flow,
and we never handle passwords. A `Backend` adapter trait maps each CLI's JSON event stream onto our thread events.
Codex and Gemini both act as MCP clients, so they **can** use our orchestrator tools. Fallback on a usage limit is
a per-user setting: **off** (the default), **ask** or **auto**. The safer alternatives come first (C0): stretch the
plan, the existing paid API fallback, a fixed account per workspace, and cross-provider fallback.
Build order: a fixed account per workspace (wave 1), then the Codex adapter (2), local and Gemini (3), and the
limit fallback chain (4), then a small paid API step (5). Fallback is off by default, and so is its API step.

Users are responsible for complying with their providers' terms.

---

## Part A: Current state (from the code)

Paths are under `src/` unless stated.

**How a thread runs.** One path for every thread: the `claude` CLI started by `build_command`
(runner.rs:375). The exe comes from `settings.claude_exe()` (config.rs:432-446). The flags are:
- `-p --input-format stream-json --output-format stream-json --verbose --include-partial-messages` (runner.rs:379-380).
- `--permission-mode` (bypassPermissions by default), plus `--permission-prompt-tool mcp__app__approve` when the
  mode isn't bypass (runner.rs:380-389).
- `--setting-sources`, the `--disallowedTools` / `--allowedTools` lists, and `--strict-mcp-config` (runner.rs:393-415).
- `--resume=<id>`, `--resume-session-at`, `--fork-session` (runner.rs:420-428), then `--model` and `--effort` (430-433).
- `--append-system-prompt-file` (436-445), `--mcp-config <tmpfile>` (452-458), and a mandatory `--settings <file>`
  (479-493).

The CLI's flag support is detected from `--help` and cached (runner.rs:149-160).

Environment handling:
- All routing variables (`ANTHROPIC_*`, `CLAUDE_CODE_USE_*`) are stripped (runner.rs:470-474, 559-562).
- `--settings` pins `ANTHROPIC_BASE_URL` and blanks the provider flags (runner.rs:543-576).
- **`CLAUDE_CONFIG_DIR` is never set.** It is only read, to block a user-settings check (local_ai.rs:552-559).

**Stream parsing.** `run_once` (runner.rs:686, match at 806-850) handles these events:
- `system/init` gives `apiKeySource`.
- `rate_limit_event`.
- `assistant` gives usage for the context meter.
- `result` gives text, `is_error`, cost, turns and duration.

Every line also goes to `on_line` for the UI (runner.rs:868).

**MCP tools.** `App::mcp_config` (app.rs:2468-2475) writes
`{"mcpServers":{"app":{"type":"http","url":"http://127.0.0.1:<port>/mcp/<key>","headers":{token, secret}}}}`.
- The secret is a per-turn random value (app.rs:2490-2497), revoked when the turn ends (2479-2482) and checked at
  web.rs:274.
- **A streamable-HTTP MCP server with headers is all another CLI needs to reuse it.**

**Backends and the mix router.**
- `BACKENDS = plan|api|auto|local` (config.rs:10). `local` comes only from a `local:<name>` model string
  (config.rs:161-178).
- `resolve_backend` (app.rs:2863-2876) splits plan and api by the workspace `api_mix` (0-10) and the API cost share
  over the last 24h.
- `thread_backend_for` (app.rs:4708-4722) adds the business capacity and spend caps.
- Every cloud call goes through the `claude` CLI. The only raw HTTP model call is the local benchmark
  (local_setup.rs:945-982).

**Usage-limit detection and auto-restart.**
- A `rate_limit_event` with `status=="rejected"` sets `limited` and `resets_at` (runner.rs:814-818).
  `looks_limited` (675-684) also catches a 429 or "limit…reset" result text.
- A limited result kills the process tree (runner.rs:869-876).
- In `auto` mode with an API key, the turn reruns on api with `--resume` and a "cut off by a usage limit" prefix
  (runner.rs:941-965). **This is the only failover that exists today: plan to api, same account and same provider.**
- `resume_after_limit` (app.rs:953-964) schedules a canned resume message at `resets_at + 60s`, or now + 30 min
  when no reset time was given (`schedule_resume`, app.rs:995-1023). Pending resumes survive an app update
  (app.rs:966-991).

**Plan usage.** The only source is `rate_limit_event.rate_limit_info.unifiedWindows` (five_hour and seven_day
utilization and reset times), read by `observe_plan_usage` (app.rs:2584-2606) and kept for 8 days.
- A manual refresh runs a one-word `claude-haiku-5-5` turn (app.rs:2608-2637), exposed over MCP as `plan_usage`
  (mcp.rs:1354).
- A reading goes stale after 30 min (app.rs:6583).
- Usage is global today, **not per account**.

**Local AI.** The local path is the `claude` CLI pointed at a loopback **Anthropic Messages API** server
(config.rs:60), not an OpenAI-compatible one.
- The CLI runs with `ANTHROPIC_BASE_URL` / `ANTHROPIC_AUTH_TOKEN` set and every model tier pinned to the local
  model (runner.rs:582-596). A preflight checks `/health` or `/v1/models` (598-619).
- `local_supervisor.rs` runs `llama-server`. `local_setup.rs` is a Claude-run setup thread with gated downloads
  (lines 1-30).
- Capability ladder (local_ai.rs:136-149):
  - L1 is Read/Glob/Grep.
  - L2 adds Edit/Write and needs an open task file plus a **linked git worktree** (`check_own_worktree`,
    local_ai.rs:166-193).
  - L3 (Bash) is disabled (local_ai.rs:33).
- Always denied (local_ai.rs:21-50): web tools, subagents, git commit/push, and edits to `.claude`, `.mcp.json`
  or `.git`. `--strict-mcp-config` is always on, so a local thread sees only our MCP server. `NEVER_LOCAL` roles
  are refused (52-58).
- Task-file executor: `plan_exec::gate` allows one local turn per task, with at most 15 steps. After 2 failures
  the task escalates to a Claude builder (plan_exec.rs:24-26; app.rs:2710-2749).
- `local_eval.rs` scores a model on a fixture repo, requiring a 90% pass rate. Its UI isn't wired yet (line 14).

**Where model ids assume Claude.**
- `create_thread_as` and `configure_thread` (app.rs:831-931) only split off `local:`. Cloud ids pass to `--model`
  unchecked.
- `check_model_id` (app/setreq_app.rs:322-330) is a character and length filter only.
- MCP `spawn_thread` / `configure_thread` take a free-text `model` (mcp.rs:505-513, 593-598), with Claude examples.
- Hardcoded `claude-haiku-5-5` probes (app.rs:2433, 2615), the model-guidance prompt text (app.rs:200-212,
  4223-4235), and the UI list `MODELS` (ui/app.js:25, picker at 3497-3505, `modelLabel` at 112). The new-thread
  datalist is at ui/index.html:111-124.

**Credentials.**
- `api_key` and `local_token` are **plaintext** in `settings.json` (config.rs:32-35, 62-63).
- The vault (vault.rs) is `vault.json`, encrypted with DPAPI for the current user (vault.rs:339-372), with the scopes
  approved, all and app, and redaction of secret values from output (45-146).
- Plan logins are left to the CLI (setup.rs:22-26). Login status comes from `claude auth status` (setup.rs:49-66).

---

## Part B: External research

The research was done by web search on 2026-12-05. Vendor docs move fast, so re-verify each item before building.

### OpenAI Codex CLI
- **Sign in with ChatGPT:**
  - It covers Free, Go, Plus, Pro, Business, Edu and Enterprise. An API key is the alternative.
    https://learn.chatgpt.com/docs/auth, https://learn.chatgpt.com/docs/pricing
  - Headless machines can use `codex login --device-auth` (beta).
- **Headless:** `codex exec --json` prints JSONL events: `thread.started`, `turn.started`, `turn.completed`
  (usage: input, cached, output and reasoning tokens), `turn.failed`, `error`, and `item.started` /
  `item.completed`. Items cover messages, reasoning, commands, file changes, MCP tool calls and plan updates.
  - Resume with `codex exec resume <SESSION_ID>`.
  - `--full-auto` has been removed. https://learn.chatgpt.com/docs/non-interactive-mode
- **MCP client: yes.** Configured under `[mcp_servers.<name>]` in `config.toml`.
  - Streamable HTTP takes `url` plus `http_headers` / `env_http_headers` / `bearer_token_env_var`.
  - Other keys: `tool_timeout_sec` (default 60), `enabled_tools`, and per-tool `approval_mode`.
  - MCP tool calls show up in `exec` JSONL. https://learn.chatgpt.com/docs/extend/mcp?surface=cli
- **Sandbox and approvals:**
  - `--sandbox read-only|workspace-write|danger-full-access`; network is off in workspace-write by default.
  - `approval_policy` is `on-request` or `never`; `never` is recommended for exec.
  - The Windows native sandbox (`mxc`) works without admin.
  - https://learn.chatgpt.com/docs/agent-approvals-security, https://learn.chatgpt.com/docs/windows/windows-sandbox
- **Several accounts:**
  - `CODEX_HOME` (default `~/.codex`) holds `config.toml` and `auth.json`. One CODEX_HOME per account is the
    common pattern, though OpenAI doesn't document it.
  - Force `cli_auth_credentials_store = "file"` so a shared OS keyring can't mix the accounts.
  - https://learn.chatgpt.com/docs/config-file/config-advanced, https://learn.chatgpt.com/docs/auth
- **Limits:**
  - Plans have 5-hour and weekly windows, and `/status` shows them. https://learn.chatgpt.com/docs/pricing
  - No `rate_limits` event is documented in exec JSONL. A limit arrives as an `error` / `turn.failed` message
    ("You've hit your usage limit … try again at <local time>"; user reports, not official).
    https://community.openai.com/t/codex-rate-limits-discussion-thread/1378553
  - We parse that text, best effort.
- **Models:**
  - Chosen with `-m <id>` (for example the current gpt-6.x family). https://learn.chatgpt.com/docs/models
  - Custom `[model_providers.<id>]` takes a `base_url`, but `wire_api = "responses"` is the only option left, so
    the server must serve `/v1/responses`.
  - `--oss` with `ollama` / `lmstudio` is built in.
  - https://learn.chatgpt.com/docs/config-file/config-reference, https://docs.ollama.com/integrations/codex

### Google Gemini CLI
- **Consumer sign-in is gone from Gemini CLI.**
  - Since 2026-06-18, Gemini CLI no longer serves Google AI Pro/Ultra or free Code Assist individual accounts;
    their replacement is **Antigravity CLI**.
  - Gemini CLI still works with Code Assist Standard/Enterprise licenses, paid Gemini API keys and Vertex AI.
  - https://developers.googleblog.com/en/an-important-update-transitioning-gemini-cli-to-antigravity-cli/,
    https://geminicli.com/docs/resources/quota-and-pricing
- **Headless:** `gemini -p … -o stream-json` prints JSONL: `init` (session id, model), `message`, `tool_use`,
  `tool_result`, `error`, `result` (stats).
  - Exit codes: 1 is an API error, 53 is the turn limit.
  - Resume with `-r latest|<idx>`; choose the model with `-m`.
  - https://geminicli.com/docs/cli/cli-reference, https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/headless.md
- **MCP client: yes.** `mcpServers` in `settings.json` takes `httpUrl` (streamable HTTP) plus `headers`,
  `includeTools` / `excludeTools` and `trust`. `--allowed-mcp-server-names` limits which servers load.
  https://geminicli.com/docs/reference/configuration
- **Sandbox and approvals:**
  - `--approval-mode default|auto_edit|yolo|plan`.
  - `-s` sandbox: docker/podman, macOS seatbelt, or `windows-native`.
- **Several accounts:** `GEMINI_CLI_HOME` relocates `.gemini`, which is documented. The name of the credential
  cache file isn't documented.
- **Limits:**
  - Daily request caps per tier (for example 1,500 a day for Code Assist Standard).
  - On a quota error the CLI may offer a model **fallback**, which needs consent by default. We'd turn fallback off
    so a limit is reported instead of silently changing the model.
  - The exact 429 text isn't documented. https://geminicli.com/docs/cli/model-routing
- **Antigravity CLI** (`agy`): Google-account login works headless (it prints a URL and takes a pasted code), and
  MCP is configured through `mcp_config.json` (stdio, or HTTP via `serverUrl`). A "Headless mode" docs page exists,
  but I didn't verify its flags or JSON output.
  https://codelabs.developers.google.com/antigravity-cli-hands-on, https://antigravity.google/docs/mcp

### Claude Code
- **Several accounts: officially documented.** Give each account its own `CLAUDE_CONFIG_DIR`. Each dir keeps its
  own claude.ai login, settings and history; on Windows the credentials are in `<dir>\.credentials.json`.
  https://code.claude.com/docs/en/authentication
- `claude setup-token` with `CLAUDE_CODE_OAUTH_TOKEN` is an alternative. `ANTHROPIC_API_KEY` takes precedence over
  it, and we already strip that variable.
- **Limits:**
  - `rate_limit_event` / `rate_limit_info` (status, resetsAt, utilization) is what we already parse. Its schema is
    not officially documented.
    https://code.claude.com/docs/en/agent-sdk/typescript
  - The statusline exposes `rate_limits.five_hour` / `seven_day` with `used_percentage` and `resets_at`.
    https://code.claude.com/docs/en/statusline
  - Retries arrive as `system/api_retry` with `error: rate_limit`. https://code.claude.com/docs/en/headless

### Local models as a full thread backend

| Option | Pros | Cons |
|---|---|---|
| **A. Claude CLI + Anthropic-API local server (today)** | Already built and guarded (L1/L2, worktree, deny list). | Needs a server that speaks the Anthropic API (llama.cpp does). Prompts are tuned for Claude. |
| **B. Codex CLI → local `/v1/responses`** | Same parser as the ChatGPT path, built-in sandbox, MCP. Ollama is first-class. | Responses API only, so llama.cpp may need a proxy. Needs 64k+ context. https://docs.ollama.com/integrations/codex |
| **C. Another agent CLI (opencode, Qwen Code, goose)** | Wide OpenAI-compatible support, MCP. | One more event format. Weaker or no sandbox. https://opencode.ai/docs/cli/ |
| **D. Our own executor (chat-completions loop + our MCP client)** | Full control over the tool list, `num_ctx` and tool-call repair. Works with any endpoint. | We'd build edits, shell, sandbox and resume ourselves. Most work. |

**Recommendation:** keep A as the default local backend. Add **"openai-compatible" as option B** (Codex CLI with a
custom `model_provider`), since it reuses the codex-cli adapter. Don't build D unless the evals (`local_eval.rs`)
show A and B can't reach the 90% bar. Known local caveats: silent context truncation (Ollama `num_ctx`) and flaky
tool calls on small models.

### Provider terms (for information only; nothing is gated on this)

None of the three providers' terms mentions holding several accounts. Quotes are verbatim and fetched 2026-12-05.

| Provider | (a) Several accounts per person | (b) Switching accounts to get past usage limits | (c) Driving the subscription CLI from another app |
|---|---|---|---|
| Anthropic | **Unclear.** "You may not share your Account login information … or make your Account available to anyone else" ([consumer terms](https://www.anthropic.com/legal/consumer-terms)) | **Unclear, leans forbidden.** "Advertised usage limits for Pro, Max, and Ultra plans assume ordinary, individual usage" ([legal & compliance](https://code.claude.com/docs/en/legal-and-compliance)), and the consumer terms bar "bypassing any of our systems or protective measures" | **Split.** Third-party login is forbidden: "does not permit third-party developers to offer Claude.ai login … or to route requests through Free, Pro, Max, or Ultra plan credentials". The unmodified CLI is allowed by implication: the page does not "prevent an end user from signing in to the unmodified Claude Code binary with their own Claude subscription" ([legal & compliance](https://code.claude.com/docs/en/legal-and-compliance)) |
| OpenAI | **Unclear.** "You may not share your account credentials or make your account available to anyone else" ([terms of use](https://openai.com/policies/row-terms-of-use/)) | **Unclear, leans forbidden.** You may not "circumvent any rate limits or restrictions or bypass any protective measures" ([terms of use](https://openai.com/policies/row-terms-of-use/)) | **Unclear.** No official text on third-party use of the ChatGPT login. Nearest clause: "Automatically or programmatically extract data or Output" ([terms of use](https://openai.com/policies/row-terms-of-use/)) |
| Google | **Unclear.** No specific clause. Nearest: "You must not abuse, harm, interfere with, or disrupt our services or systems" ([Google terms](https://policies.google.com/terms)) | **Unclear.** Bars "bypassing our systems or protective measures" ([Google terms](https://policies.google.com/terms)) | **Forbidden for third-party OAuth use.** "using third-party software, tools, or services (for example, using OpenClaw with Gemini CLI OAuth) … is a violation". Running the CLI itself as a subprocess isn't addressed, so that part is unclear ([Gemini CLI ToS](https://github.com/google-gemini/gemini-cli/blob/main/docs/resources/tos-privacy.md)) |

Design consequence: we only ever run each vendor's **own, unmodified CLI** with the user's own login, and we never
read or reuse its OAuth tokens. Same-provider limit-hopping is the riskiest piece, so it comes last, opt-in.

---

## Part C: Design

### C0. Lower-risk alternatives (same goal: keep working when an account runs out)

Ranked from lowest to highest risk. Risk here means terms risk (Part B table) plus build risk.

| Rank | Option | Risk | Exists today | Fit with the adapter design |
|---|---|---|---|---|
| 1 | **Stretch the plan:** route cheap roles (lookups, summaries, task-file steps) to Haiku or local, and queue non-urgent turns until the reset | **None.** Ordinary use of one account. | Partly. Queue-until-reset is `resume_after_limit` / `schedule_resume` (app.rs:953-1023). Local executor via `plan_exec` (app.rs:2710-2749). Capacity gates (capacity.rs:184). | Needs no adapter. A role → model preference (C3) plus a "near the limit" gate that defers low-priority spawns. |
| 2 | **Paid API-key fallback** | **Low.** The API key is the vendor-sanctioned automated route, but it costs money. | Yes. `auto` reruns on api (runner.rs:941-965). Business paid orders use `paid_api_fallback` + `paid_api_cap_usd` (store.rs:442, capacity.rs:224, app.rs:4708-4722). | Small extension: the last step of the fallback chain (C4), **off by default**, capped per workspace (wave 5). |
| 3 | **Static account assignment:** account A for workspaces X and Y, account B for Z, fixed by the user, with no switching when one hits its limit | **Low.** Several Claude accounts through `CLAUDE_CONFIG_DIR` is officially documented. There's no switching to get around a limit; each account just covers its own work. Only (a) is unclear. | No | Wave 1. An `account` field on each workspace (and an optional one per thread) selects the config dir. One limit pauses only that account's workspaces. |
| 4 | **Cross-provider fallback, one account each:** the next turns go to Codex/ChatGPT, Gemini or local | **Low to medium.** One account per service, so (a) and (b) don't arise. (c) relies on running each vendor's own CLI. Context is lost, so it's a handoff, and output quality changes. | No | Waves 2-4: the `Backend` trait, the adapters, then the fallback engine (C4). |
| 5 | **Same-provider switching** (two plans of one service, switch on a limit) | **Highest.** (b) leans forbidden for Anthropic and OpenAI. | No | Wave 4, default off (C4). |

### C1. Providers and accounts

```
Provider kind: claude-cli | codex-cli | gemini-cli | openai-compatible | api-key
Account { id, provider, label, config_dir, enabled, priority, models[], last_usage, cooldown_until }
```

| Kind | Binary | Account isolation | Sign-in |
|---|---|---|---|
| claude-cli | `claude` | `CLAUDE_CONFIG_DIR=<acct dir>` | user runs `claude /login` in that dir |
| codex-cli | `codex` | `CODEX_HOME=<acct dir>`, `cli_auth_credentials_store="file"` | user runs `codex login` (or `--device-auth`) |
| gemini-cli | `gemini` (or `agy` later) | `GEMINI_CLI_HOME=<acct dir>` | user runs the CLI's Google login, or uses a key |
| openai-compatible | `codex` (option B) | per-account `CODEX_HOME` holding a `model_providers` entry | base URL (loopback only by default) plus an optional key |
| api-key | `claude` (today's `api`) | none | key in the vault |

- **Account dirs** live under `<ORCH_HOME>/accounts/<id>/`, are created by us and are empty. We never copy, read or
  parse the credential files inside them.
- **Sign-in:** the "Add account" button creates the dir and shows the exact command for the user to run in their
  own terminal, for example `CLAUDE_CONFIG_DIR=… claude /login`. We never open a browser or a console. Then
  "Check" runs the CLI's own status command (`claude auth status`, `codex login status`) with that dir's env.
- **Storage:** non-secret account metadata goes in `settings.json` (`accounts: []`). Every key goes in the **vault**
  (scope `app`, never exported to sessions): API keys, openai-compatible keys, and a Gemini API key.
  - Wave 1 moves today's plaintext `api_key` / `local_token` (config.rs:32-35, 62-63) into the vault and migrates
    them.
- **The "default" account** for each kind is the CLI's normal home dir (no env var set). Existing installs keep
  working unchanged.

### C2. The `Backend` adapter trait

```rust
trait Backend {
    fn kind(&self) -> ProviderKind;
    fn capabilities(&self) -> Caps;      // mcp, resume, sandbox, edits, shell, images, effort, usage_windows
    fn build_command(&self, spec: &TurnSpec, acct: &Account) -> Result<Command>;  // env isolation + flags
    fn parse_line(&mut self, line: &str) -> Vec<ThreadEvent>;   // Init{session}, Text, ToolUse, Usage, Limit{resets_at}, Result
    fn mcp_attach(&self, cfg: &McpConfig, acct_dir: &Path) -> Result<McpAttach>; // flag, temp config, or env
    fn resume_args(&self, session: &str) -> Vec<String>;
    fn classify_limit(&self, ev: &ThreadEvent, exit: i32) -> Option<Limit>;
    fn models(&self) -> Vec<ModelInfo>;   // static list + free text
}
```

- `runner.rs` keeps the process supervision (kill tree, timeouts, the `on_line` sink) and calls the adapter for
  the flags and the parsing.
- `ClaudeCli` is a move of today's code, with no behaviour change.

| Capability | claude-cli | codex-cli | gemini-cli | openai-compatible (codex) |
|---|---|---|---|---|
| Our MCP tools | yes (`--mcp-config`) | yes: per-turn `-c mcp_servers.app.url=…` and `env_http_headers` pointing at a turn-scoped env var | yes: `httpUrl` + `headers` in the account's settings.json, written per turn | yes (depends on how well the model handles tools) |
| Permission prompt tool (`mcp__app__approve`) | yes | **no**; replaced by the sandbox + approval policy | **no**; same | no |
| Resume | `--resume` | `exec resume <id>` | `-r` (index-based, weaker) | `exec resume` |
| Usage windows | `rate_limit_event` | `/status` only; limits parsed from error text | none (daily caps) | none |
| Tool deny list | `--disallowedTools` | `disabled_tools` (MCP only), sandbox for the rest | `excludeTools`, `--allowed-mcp-server-names` | same as codex |
| Effort | `--effort` | `-c model_reasoning_effort=` | none | none |

What degrades:
- **Without our approve tool**, a non-Claude thread can't route a single tool call to the Needs-you list. Its
  safety comes from the CLI's sandbox plus our own MCP-side gates (C6).
- **Gemini resume** is by index, so a resume can pick the wrong session.
- **A model without tool calling** gets no orchestrator tools; we mark it `mcp: false` and refuse roles that need
  them.

### C3. Per-thread model choice

- **Model string:** `<provider>[@<account>]:<model>`, for example `codex:gpt-6.2-sol`,
  `claude@work:claude-opus-5-5` or `local:qwen3-coder`.
  - A bare id (`claude-opus-5-5`) still means claude-cli, so existing threads and the MCP schemas keep working.
  - `local:` keeps its current meaning.
- **Validation:** extend `check_model_id` (setreq_app.rs:322-330) and `split_local_model` (config.rs:171-178) into
  one `parse_model_ref`. The provider must be known and enabled. The account must exist and belong to that
  provider. The model may be free text, with the same charset rule.
- **MCP:** `spawn_thread` / `configure_thread` (mcp.rs:505-513, 593-598) take the same string; the schema text
  lists the enabled providers. A new read-only MCP tool, `list_models`, returns `{provider, account, model, caps}`
  so the orchestrator can choose.
- **UI:** `MODELS` (ui/app.js:25) is replaced by `/api/models`. The picker groups models by provider and account
  and shows a capability badge ("no tools", "no resume"). Free text stays allowed.
- **Roles and reviewers:**
  - Roles get a `models: [ordered refs]` preference. The role guard (`NEVER_LOCAL`-style) becomes `requires: caps`.
    For example, a reviewer needs `mcp`, and a builder needs `edits + sandbox`.
  - Spawning with a model that lacks a required capability is refused with a clear error, never silently downgraded.
  - The model guidance prompt (app.rs:200-212, 4223-4235) is generated from `list_models`, not hardcoded.

### C4. Account rotation on a usage limit

- **Setting:** `rotation: off | ask | auto`, global with a per-workspace override. **Default: off.**
  - **off:** today's behaviour: pause and resume at the reset time (app.rs:953-1023).
  - **ask:** the Needs-you list gets "Account X is limited until 15:40. Switch this thread to Y?" with the
    candidates. Without an answer, the thread waits for the reset as it does under off.
  - **auto:** switch without asking, by the order below.
- **Fallback chain:** an ordered list of steps. Each step has its own toggle, and the user can reorder them.
  Nothing switches while rotation is off.

  | Default order | Step | Default | Mechanism |
  |---|---|---|---|
  | 1 | Other accounts of the same provider | off | handoff (below) |
  | 2 | Next provider (Codex, Gemini), by account priority | on | handoff |
  | 3 | Local (`local:` or openai-compatible) | on | handoff; refused for `NEVER_LOCAL` roles |
  | 4 | Paid API key | **off** | today's `--resume` rerun on api (runner.rs:941-965), so context is kept. Capped per workspace by `paid_api_cap_usd`. |

  Step 4 generalises `paid_api_fallback` (store.rs:442, capacity.rs:224) from business paid orders to every
  workspace. Existing installs that already run `thread_backend = auto` with a key keep that step preset on, so
  their behaviour doesn't change silently.
- **Within a step:** candidates are tried in the user-set `priority` order.
  - Skip accounts whose `cooldown_until > now`.
  - Skip accounts whose last reading is ≥ 95% used (claude only).
- **Cooldown:** when an account is limited, `cooldown_until = resets_at` (or now + 30 min when no reset time was
  given, the same fallback as today). It persists in the account record, so it survives a restart.
- **Mid-turn thread:**
  - **Same provider, different account:** sessions are stored in the account's config dir, so `--resume` across
    `CLAUDE_CONFIG_DIR`s can't be relied on. We therefore treat every switch as a **handoff**: the existing handoff
    path writes a summary prompt from our own transcript, and the new account starts a fresh session with that
    summary plus "the previous turn was cut off". This is the same shape as runner.rs:941-965, without `--resume`.
  - **Cross-provider:** always a handoff, with the same mechanism. The thread's model string changes and the UI
    shows a "switched to codex:… (handoff)" marker.
  - Worktree and task file stay unchanged. Partial file edits from the killed turn stay on disk, and the handoff
    prompt says so.
- **Loop guard:** at most N = number of enabled accounts switches per turn. When every account is limited, fall
  back to the earliest reset time.
- **API spend:** only step 4 spends money. It never runs unless the user turns it on, and it stops at the cap.

### C5. Per-account usage display

- `observe_plan_usage` (app.rs:2584-2606) is keyed by account id. Claude accounts get five-hour and weekly bars
  from `rate_limit_event`.
- Codex accounts show the last limit message and reset time, plus token totals from `turn.completed.usage`. There
  are no percentage windows unless a documented source appears.
- Gemini accounts show a requests-today count from our own records against the tier cap the user picks.
- The usage probe becomes per account and per provider (no hardcoded haiku). The `plan_usage` MCP tool returns an
  array per account.

### C6. Security

- **Tokens:** CLI logins stay in the CLI's own files under the account dir, created by the CLI with its own file
  permissions. We never read or move them.
  - Our own keys go in the DPAPI vault (scope `app`).
  - Account dirs are excluded from backups and exports, and from every MCP or file tool (added to the
    local_ai.rs:21-50 deny list and to the path guards).
- **Env isolation:** each adapter strips the other providers' routing and key variables (`OPENAI_*`,
  `CODEX_API_KEY`, `GEMINI_*`, `GOOGLE_*`, `ANTHROPIC_*`) and sets only its own account var. This generalises
  `is_routing_var` (runner.rs:559-562). Vault scope `all` secrets are never exported to non-Claude CLIs by default.
- **Guard model for non-Claude CLIs:**
  - **codex:** `--sandbox workspace-write` (network off) and `approval_policy=never`, with `-C <worktree>` for
    builders.
  - **gemini:** `--approval-mode auto_edit` with `-s` (sandbox), never `yolo`, unless the user turns it on per
    workspace.
  - **Read-only roles:** `--sandbox read-only` / `--approval-mode plan`.
  - The non-Claude CLIs' config files (`.codex/`, `.gemini/`) join the edit deny list.
- **Our gates still hold**, because every safety-critical action is an **MCP tool on our server** (approve,
  setting changes, Needs-you, preview, spawn). The server's checks don't depend on which agent calls it: the
  per-turn secret, role checks, and window-only Approved for downloads and safety actions (wry IPC / signed
  intents).
  - What's lost is the CLI-level per-tool prompt. So non-Claude threads can't use `bypassPermissions`-style
    "anything goes", and anything outside the sandbox goes through an MCP tool we gate.
- **Local option B** keeps the loopback-only URL check (config.rs:182-198), the worktree rule and the L1/L2
  ladder, mapped to `read-only` / `workspace-write`.

### C7. Waves

Each wave gets a fresh Opus reviewer per the playbook.

| # | Scope | Files | Builder | Tests |
|---|---|---|---|---|
The agreed scope is a fixed account per workspace, cross-provider fallback, and same-provider switching (default
off), and an optional paid API step (default off), all in one build cycle.

| # | Scope | Files | Builder | Tests |
|---|---|---|---|---|
| 1 | **Fixed account per workspace (C0 #3).** Account records for every kind (only claude-cli is runnable in this wave). "Add account" shows the login command. `claude auth status` per account. An `account` field per workspace with an optional per-thread override. `CLAUDE_CONFIG_DIR` set in `build_command`. Usage keyed per account in `observe_plan_usage`. Move `api_key` / `local_token` into the vault. | config.rs, runner.rs, app.rs, setup.rs, vault.rs, store.rs, ui/app.js | Opus **high** (credentials) | env-isolation test (the right dir set, foreign vars stripped; mutation: drop the strip); a limit on account A doesn't pause workspace Z on account B; vault migration; fake-CLI turns under two account dirs |
| 2 | **Backend trait + codex-cli adapter.** Move Claude behind the trait (no behaviour change). Codex exec JSONL parsing, MCP attach via `-c` and an env header, sandbox mapping, limit text classifier, `CODEX_HOME` per account. `provider:model` refs, `list_models`, the picker, role `requires: caps`. | new backend/{mod,claude,codex}.rs, runner.rs, mcp.rs, app.rs, ui | Opus **high** (MCP secret handling) | golden JSONL fixtures; the MCP secret is never in argv (mutation: put it there → fail); fake `codex` turn; a reviewer on a no-mcp model is refused |
| 3 | **Local (openai-compatible via codex) + gemini-cli adapter** (API key / Code Assist / Vertex, `GEMINI_CLI_HOME`, fallback disabled). Re-check Antigravity CLI headless. | backend/codex.rs, backend/gemini.rs, local_ai.rs, config.rs | Opus medium | loopback-only URL guard (mutation); L1→read-only, L2→workspace-write mapping; gemini fixtures; index-resume guard |
| 4 | **Limit fallback engine (C4).** `rotation: off/ask/auto` (default **off**), scopes cross-provider and same-provider, priority, cooldown, handoff, loop guard, per-account usage UI. | app.rs (resume_after_limit, schedule_resume), runner.rs, store.rs, ui | Opus medium | fake limit: off waits; ask raises a need; auto hands off cross-provider (claude→codex) and same-provider (A→B) by scope; all limited → earliest reset; the cooldown survives a restart; default is off (mutation: flip the default → test fails) |
| 5 | **Paid API step (small).** Chain step 4: widen `paid_api_fallback` / `paid_api_cap_usd` from business paid orders to every workspace, and migrate existing `auto` users. | capacity.rs (thread_backend), app.rs (thread_backend_for), setreq_app.rs | Opus medium | off for a new install (mutation: default on → fail); the cap stops spend (mutation: drop the check); an existing `auto` + key install keeps its fallback; the business tests stay green |

Waves 1 and 2 land first. Waves 3-5 follow in the same build cycle, so nothing is deferred.

### C8. Open questions (each with a recommended default)

1. **Account switch within the same provider: handoff, or try `--resume` by copying session files across config
   dirs?** Recommended: handoff only. It's simpler, and we never touch the CLI's private files.
2. **Wave 1 granularity:** pin the account per workspace only, or also allow a per-thread override? Recommended:
   per workspace, with an optional per-thread override.
3. **Second ChatGPT/local path:** use Codex CLI for local models (option B), or build our own executor (D)?
   Recommended: B first, and D only if the evals fail.
4. **Gemini:** Gemini CLI no longer accepts Google AI Pro/Ultra or free sign-ins. Should wave 3 ship the gemini-cli
   adapter for API-key / Code Assist / Vertex users only, and add an Antigravity CLI (`agy`) adapter for Google
   accounts once its headless and JSON output is verified? Recommended: yes, both; `agy` joins wave 3 if it
   verifies in time.
5. **Non-Claude builders:** allow write access (codex `workspace-write`) from day one, or start read-only (reviews
   and research) for one release? Recommended: read-only for one release, then writes inside worktrees only.
6. **Where the "Add account" login command runs:** show it to copy, or offer an opt-in hidden-terminal flow?
   Recommended: show it to copy. Nothing opens on the desktop.
