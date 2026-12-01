# Local-model worker threads: design (2026-12-01)

Status: design only, nothing built. Research by web search on 2026-12-01; versions need re-checking at build time.

## TL;DR

Keep Claude Code as the agent and add a fourth backend, `local`. A local turn runs the same `claude.exe` with
`ANTHROPIC_BASE_URL` set to the user's own server, a dummy `ANTHROPIC_AUTH_TOKEN`, the local model name, and
`CLAUDE_CODE_ATTRIBUTION_HEADER=0` so prefix caching works. No proxy is needed: Ollama, LM Studio and llama.cpp all
serve `/v1/messages` with streaming and tool use. Local threads are read-only by default, cost $0, and get their own
"local" usage bucket. **Recommended runtime: llama.cpp `llama-server` (Vulkan build) with gpt-oss-20b.**
Ollama is the easier fallback.

## 1. Which local servers speak the Anthropic Messages API

| Server | Since | Notes |
|---|---|---|
| Ollama | v0.14.0 (2026-01-16); current is 0.40.19 (2026-11-26) | Supports "a subset" of the API. `ANTHROPIC_AUTH_TOKEN=ollama`, base `http://localhost:11434`. Default context is small, so set `OLLAMA_CONTEXT_LENGTH` to 64k or more. Some models returned 500 errors on `/v1/messages?beta=true` (claude-code #51239). |
| LM Studio | 0.4.1 (2026-01-30) | Port 1234. Its docs say to set `CLAUDE_CODE_ATTRIBUTION_HEADER=0`. Users reported regressions in 0.4.19/0.4.20 with Qwen thinking templates and gpt-oss tool grammar. |
| llama.cpp `llama-server` | PR #17570, merged Jan 2026 | Serves `/v1/messages` and `/v1/messages/count_tokens`, with SSE streaming and `thinking`. Its own docs make "no strong claims" of full compatibility. Gives the most control: `--jinja`, `-c`, `--cache-reuse`, `--n-cpu-moe`. |

LiteLLM or another proxy is **not needed**. Keep it only as a fallback if a server misbehaves with Claude Code's beta
query parameters. vLLM and LMDeploy also serve `/v1/messages`, but neither is practical on Windows with AMD.

## 2. How the app launches the CLI, and where `local` plugs in

- `src/config.rs:10`: `BACKENDS = ["plan","api","auto"]`. Add `"local"`. `check_backend` (`config.rs:79`) then accepts it everywhere
  (create_thread `app.rs:671-672`, configure_thread `app.rs:707-717`, settings patch `app.rs:1834-1836`).
- `src/runner.rs:194` `build_command`. Line 252 strips `ANTHROPIC_BASE_URL` only when the app runs inside Claude, and
  257 always strips `ANTHROPIC_API_KEY/AUTH_TOKEN/CUSTOM_HEADERS`. Add a `backend == "local"` branch after the
  `api` branch (`runner.rs:260-268`) that sets `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_MODEL`,
  `ANTHROPIC_DEFAULT_{HAIKU,SONNET,OPUS}_MODEL` (all set to the local model, so no background call goes to the cloud),
  `CLAUDE_CODE_ATTRIBUTION_HEADER=0` and `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`. Pass `--model <name>` in place of
  `spec.model` (`runner.rs:221`). Do this **before** the `spec.env` loop (`runner.rs:270`), so a project secret
  can't override it the other way round. Also strip any inherited `ANTHROPIC_BASE_URL` on every non-local backend,
  not only inside Claude, so a plan turn can never be sent to the local server.
- `src/runner.rs:499-511` `run_turn`: `auto` falls back to `api` on usage limits. `local` must never fall back to the cloud
  silently. If the server is down, the turn fails with a clear "local server not reachable at <url>" message
  (preflight `GET /v1/models` with a 3 s timeout).
- `src/mcp.rs:663-672` spawn_thread passes `backend = None` and `model`. Parse `model: "local:<name>"` there (or in
  `create_thread`, `app.rs:664`): backend=`local`, model=`<name>`. `<name>` must be in the configured list
  (no free text, so the model can't pick an arbitrary endpoint). Same for configure_thread (`mcp.rs:988`).
- `src/app.rs:1220` `thread_backend_for(&row)` (`app.rs:3578`): if `row.backend == "local"`, return it before the
  plan/API mix routing (`resolve_backend`, `app.rs:2244`). The mix must never pick `local` on its own.
- Orchestrator (`app.rs:1649`) stays on Claude. A local orchestrator is out of scope.

## 3. Model shortlist (RX 9070 XT, 16 GB, RDNA4, Windows)

Claude Code's own system prompt plus tools is about 15-20k tokens. The app's MCP tools and appended prompt add more,
so plan on at least **48-64k context**. On Windows, llama.cpp Vulkan builds are the low-risk choice for RDNA4.
ROCm/HIP on Windows works but is fussier. Reports disagree on which is faster, so benchmark both with `llama-bench -p 4096 -n 256`.

| Model | Quant / fit | Context | Likely speed (estimate, unmeasured) |
|---|---|---|---|
| **gpt-oss-20b** (MoE, ~3.6B active) | MXFP4, about 13 GB, all on GPU | 64k+ (small KV, sliding window) | prefill ~3-3.6k tok/s (a 9070 XT report), gen ~80-120 tok/s |
| Qwen 3.x-35B-A3B class (MoE) | Q4_K_M ~20 GB: experts partly in RAM via `--n-cpu-moe` | 64k | prefill ~1-2k tok/s, gen ~25-45 tok/s |
| Devstral Small 24B (dense) | Q4_K_M ~14 GB, tight | 32-40k (tight with this prompt) | prefill ~0.8-1.2k tok/s, gen ~25-35 tok/s |

Quality, honestly: these models are far below Sonnet/Opus at multi-step agent work. They are **good enough for**
lookups (grep and summarise), summarising logs and diffs, polling or waiting jobs, drafting plain text, and
mechanical single-file edits from an exact file:line fix list. They are **not good enough for** code reviews, security,
auth or crypto work, design, multi-file refactors, or anything where a confident wrong answer costs more than the
saved tokens. That matches the playbook's model table: local can replace the Haiku "lookups" role, not more.

## 4. Prompt caching

- Claude Code puts a per-request attribution header at the start of the system prompt. That breaks the server's
  prefix match, so every request reprocesses the whole prompt (users measured "~90% slower").
  The fix is `CLAUDE_CODE_ATTRIBUTION_HEADER=0`. Sources disagree on whether the shell env var is honoured in older
  CLIs, so we also pass it via `--settings '{"env":{...}}'` (a file, as for the MCP config).
- llama.cpp reuses the KV cache for a matching prefix within a slot (`--cache-reuse 256`; `--cache-ram` controls
  cross-request host caching; one source says hybrid-attention Qwen3.5 models still miss). Ollama and LM Studio reuse
  the prefix in the loaded slot. With several local threads at once, each needs its own slot (`-np N`, which divides the context).
- The app's prompt is already byte-stable turn to turn (`runner.rs:225-234`), which helps.
- **Cost without caching:** 25k tokens at ~3k tok/s (gpt-oss-20b) is about 8 s per **request**. A turn makes one request
  per tool step, so 20 steps add about 3 min. On a dense 24B at ~1k tok/s it is about 25 s per step, roughly 8 min per turn. With
  caching, each step only prefills the new tokens (0.5-3k), about 1 s. Caching is therefore required, not optional.

## 5. Safety

The same guards apply unchanged: `--permission-mode`, `--disallowedTools` (`runner.rs:211`), the command-guard hooks
from `--setting-sources`, the `mcp__app__approve` prompt tool, and the no-screen rules. A weaker model is likelier to
misread instructions, loop, run a destructive command, or follow injected text in a file. So:
- Local threads default to **read-only tools**: `--tools "Read,Glob,Grep"` plus the app MCP tools (the same
  pattern as `app.rs:1651`). "Edit" mode adds `Edit,Write` (no Bash). Bash only through an explicit
  per-thread opt-in, and never with `bypassPermissions`: local+Bash forces `acceptEdits`/approval cards.
- No WebFetch/WebSearch by default. Local servers can't run Anthropic's server-side web tools anyway.
- No git commit or push from local threads (with no Bash there are none). The orchestrator commits their work after review.
- The endpoint must be loopback (`127.0.0.1`/`localhost`/`::1`) unless the user ticks "allow LAN endpoint". Its URL and
  token are user-only settings (add to `USER_ONLY_SETTINGS`, `app.rs:50`, `mcp.rs:1176`, `ui/app.js:90`).
- Required test: a fake `/v1/messages` server checks that a local turn never sends the plan OAuth token or API key,
  and that plan/api turns never reach the local URL. Mutation check: drop each env strip; the test must fail.

## 6. Usage and cost accounting

- The CLI computes `total_cost_usd` from its own price table using the model name, so a local turn may report a nonzero
  cost. Force `cost_usd = 0` and `key_source = "local (<url>)"` when `backend_used == "local"` (runner.rs, around `:370`/`:390`).
- **Bug to avoid:** `store.rs:421-436` `usage_split` counts every non-`api` backend as plan. Change it to
  match `plan`/`api` explicitly and ignore `local` there, so local turns don't skew the plan/API mix.
- Record tokens and turns for local (`record_turn_usage`, `store.rs:406`), and show a third "local" bucket
  in `usage_json` (`app.rs:2263`) and `efficiency_json` (`app.rs:2839`): turns, tokens, wall time and tokens/s, with the
  equivalent Haiku-rate cost as "saved ~$x" (labelled as an estimate). Thread rows show "local · gpt-oss-20b".

## 7. Settings and UI

New "Local model" section in Settings: enabled (off by default), endpoint URL (default `http://127.0.0.1:8080`),
token (optional, stored like `api_key`), model list (name plus context size), default tool level
(read-only/edit/bash), max parallel local threads (default 1), and a "Test" button that runs a one-word turn
(reuses `check_logins`, `app.rs:1913`). spawn_thread docs (`mcp.rs:315`) list the `local:<name>` models and the
"good for" guidance from §3.

## 8. Build slices (each ≤100 steps)

1. **Backend plumbing** (Opus medium): `BACKENDS` + settings fields + `local:` parsing + runner env branch + preflight +
   no fallback + env-isolation tests with a fake Messages server + mutation check. Review: Opus HIGH (credential routing).
2. **Tool restriction and safety** (Opus HIGH): tool levels, forced non-bypass mode with Bash, loopback check, user-only settings, tests.
3. **Accounting** (Opus medium): zero cost, `usage_split` fix with a regression test, local bucket in usage/efficiency.
4. **UI and docs** (Sonnet medium): settings section, Test button, thread badge, spawn_thread description, user guide.
5. **Manual trial** (the user, not us): install the server, run gpt-oss-20b, try 3 lookup tasks, compare with Haiku.

## Open questions for the user

1. Which runtime, if any, do you already run? **Rec:** llama.cpp `llama-server` Vulkan, or Ollama if you want one-click.
2. Starting model? **Rec:** gpt-oss-20b (fits fully in VRAM, fastest); try a 35B-A3B MoE with expert offload second.
3. Default tool level for local threads? **Rec:** read-only (Read/Glob/Grep + app tools); Edit by opt-in; Bash rarely.
4. May the orchestrator pick `local:` on its own for lookups, or only when you ask? **Rec:** on its own, read-only jobs only.
5. If the local server is down: fail, or fall back to Haiku on the plan? **Rec:** fail and tell you (no silent cloud use).
6. How many local threads at once? **Rec:** 1 (16 GB fits one 64k slot comfortably).
7. Show "saved ~$x" estimates in efficiency_report? **Rec:** yes, at Haiku rates, labelled as an estimate.

Sources: docs.ollama.com/api/anthropic-compatibility, ollama.com/blog/claude, lmstudio.ai/docs/integrations/claude-code,
huggingface.co/blog/ggml-org/anthropic-messages-api-in-llamacpp, github.com/ggml-org/llama.cpp/pull/17570,
unsloth.ai/docs/basics/claude-code (attribution header), github.com/anthropics/claude-code/issues/51239,
localaimaster.com/blog/rx-9070-xt-local-ai, kilo.ai/best-local-llm-for-coding, en.wikipedia.org/wiki/Ollama.
