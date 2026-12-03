# Performance ideas from jcode, plus a batch tool for app calls

Research only: nothing here is built yet. Written 2026-12-02.

**TL;DR**
- Almost all of the app's RAM goes to the **Claude Code CLI processes**: one per *running* turn, about 300 MB working set
  and 560 MB private commit each. Idle threads already cost nothing, because the CLI exits after every turn and the
  next turn starts it again with `--resume`. The app's MCP server is already a single in-process HTTP endpoint shared by
  all sessions.
- The biggest win we control is **a cap on concurrent turns** (by count or by free RAM), which bounds peak memory.
  Next come cheap fixes to startup latency and WebView2 memory.
- **Lead item, chosen by the user: a `batch` MCP tool.** One call runs several read-only app tools, so it takes one
  model round trip instead of N. Every model gets it, local ones included. The design is in §4.

## 1. What jcode does (and how much of it is real)

jcode is an open-source Rust coding agent. Sources: its README, Cargo.toml, docs/SERVER_ARCHITECTURE.md,
docs/HARNESS.md, docs/MEMORY_BUDGET.md, and the independent critique at botmonster.com, all read on 2026-12-02.

| Technique | Detail |
|---|---|
| One daemon for many sessions | `jcode serve` holds every session, the provider client and the MCP pool. Thin clients connect over a Unix socket. The daemon spawns detached and exits after 5 min with no clients. `/reload` execs a new binary on the same PID. |
| Small per-session cost | README: 71.3 MB for the first session, then about 3.3 MB per extra session. For comparison it lists Claude Code at 272.9 MB first and about 169 MB per extra session. |
| Fast start | README: 19.1 ms to first input. Critique: 14.0 ms to first frame and 48.7 ms to usable input. |
| Off by default | Local embeddings (tract ONNX + MiniLM, 163 crates) sit behind a non-default feature and are unloaded when idle. |
| Shared MCP | Stdio MCP servers are pool-scoped processes shared across sessions, not one per session. |
| Allocator / build | jemalloc is optional (non-default feature, "reduces fragmentation for long-running server"). The release profile is `opt-level=1`, `codegen-units=256`; a separate `release-lto` profile uses thin LTO. |
| Rendering | ratatui patched with an in-tree fork for per-frame hot paths. |
| Resume | Sessions are saved to disk and `--resume <name>` reattaches. |

Critique: every number is self-measured on one Linux machine. The low headline figure (27.8 MB) was taken with
embeddings off. With defaults the critique measured 167.1 MB, above Codex CLI. The per-session scaling claim holds up:
it measured about 10.4 MB per extra session, and 10 jcode sessions used 260.8 MB, less than one Claude Code session at
386.6 MB. Windows and macOS were not tested.

**What carries over to us:** the daemon-plus-shared-pool idea. The rest (TUI rendering, embeddings, allocator) answers
problems we don't have. Our weight sits in a process we don't write: the Claude Code CLI.

## 2. Measured: example machine (64 GB RAM, Windows 11, 14 turns running at once)

Read-only snapshot of the installed app, taken with `Get-CimInstance Win32_Process` and `Get-Process`. WS = working
set, Priv = private commit.

| Part | Count | WS | Priv | Notes |
|---|---|---|---|---|
| `orchestrator.exe` | 1 | 64 MB | 32 MB | 54 threads, 468 handles |
| WebView2 (browser, GPU, renderer, 2 utility, crashpad) | 6 | ~611 MB | ~456 MB | renderer 230 MB, GPU 93 MB |
| Claude Code CLI (`claude.exe`, one per running turn) | 14 | 4,232 MB (278–337 each) | 7,799 MB (488–624 each) | 320 MB single-file binary |
| conhost per CLI | 14 | ~126 MB | ~28 MB | one console host per CLI process |
| Tool children (bash, cargo, rustc, browsers, …) | varies | varies | varies | the work itself, not overhead |
| **Total overhead (no tool work)** | | **~5.0 GB** | **~8.3 GB** | |

- **Per idle thread: 0 MB.** No process stays alive between turns. `runner.rs` `run_once` closes stdin after the
  `result`, the CLI exits, and a 30 s linger timer kills it if it doesn't.
- **Per running turn: ~300 MB WS / ~560 MB commit**, plus its tool children. This was the same whether the turn was
  using CPU or waiting: over a 10 s sample every CLI used 0.1–0.7 s of CPU and memory didn't move.
- WS includes pages of the 320 MB binary that are shared between processes. Private commit is the figure that fills RAM
  and the pagefile.
- **Start cost (measured):** `claude --version` takes 73–117 ms and `claude --help` takes 310 ms.
- **Start cost (not measured):** the time from spawn to the first API request. The app logs no timestamp for spawn →
  `system/init` → first stream event. Resume transcripts on the example machine were 0.3–4.6 MB of JSONL, and the CLI
  parses the whole file on every turn. jcode's README puts Claude Code at 3.5 s to first input on Linux, which is a
  plausible order of magnitude but was not measured here.
- **Code path to the first request:** `run_turn` → `run_once` → `build_command` (runner.rs:278). That step writes 2–3
  temp files (system prompt, MCP config, settings) and runs `supports_flag` for `--system-prompt-snapshot` and
  `--settings`. Each check costs one `claude --help` (about 310 ms) the first time, and again after every CLI update
  (only "yes" answers are cached). Then the app spawns the CLI. The CLI loads settings, connects to the app's MCP
  endpoint over HTTP, reads the resume JSONL, and sends the request.

## 3. Idea menu (ranked by impact ÷ effort)

| # | Idea | Expected gain | Effort | Risk | Files |
|---|---|---|---|---|---|
| 1 | **`batch` MCP tool** (user's choice, design in §4) | Turns N consecutive read-only app calls into one model round trip. Each round trip saved avoids a full context re-send and about 2–10 s of latency. | M | Low if the gates are reused (see §4) | `src/mcp.rs`, `ui/app.js`, prompt text in `src/app.rs` |
| 2 | **Log the time to the first request**: record spawn → `system/init` → first `stream_event` per turn in the turn record and `timing_report` | Turns the unmeasured part of §2 into data. Every other latency idea depends on it. | S | None | `src/runner.rs` (`run_once`), `timing_report` in `src/mcp.rs` |
| 3 | **Cap concurrent turns**: a setting such as "at most N turns at once" or "start a turn only if X GB is free". Extra turns wait as `queued`. | Bounds peak memory to about N × 560 MB of commit. The example machine reached 7.8 GB at 14 turns. | M | Turns wait longer. The cap must never block the orchestrator's own turn or a stop. | turn start in `src/app.rs`, `src/config.rs`, settings UI in `ui/app.js` |
| 4 | **Run the `--help` flag checks at startup** in the background (`spawn_blocking`), and again when the CLI file changes | Saves about 0.3–0.6 s on the first turn after launch or after a CLI update | S | None. The checks already fail closed. | `src/runner.rs`, app startup in `src/main.rs` |
| 5 | **Low WebView2 memory while hidden**: when the window goes to the tray, set `ICoreWebView2_19::MemoryUsageTargetLevel = Low` (via wry's Windows controller), set it back to Normal on show, and pause the 120 ms spinner while `document.hidden` | Estimated 100–300 MB while hidden (the renderer is 230 MB and the GPU process 93 MB) | S–M | Showing the window again is a little slower | `src/main.rs` (`run_windows`), `ui/app.js` |
| 6 | **Opt-out for the user's own MCP servers in threads**: each turn's CLI starts its own copy of every stdio MCP server in the user's config, so N turns run N copies. Offer a per-workspace "threads use only the app's tools" (`--strict-mcp-config`, already wired as `strict_mcp`). | Each server's RSS × number of concurrent turns. The example machine has none configured, so 0 there. | S | Threads lose those tools | `src/app.rs` (TurnSpec `strict_mcp`), settings UI |
| 7 | **Keep-warm window**: after a turn, keep the orchestrator's or an active chat's CLI alive for T seconds and send the next message over stdin (stream-json takes several turns) instead of respawning | Saves CLI start plus resume parse per follow-up (estimated 1–3 s, unmeasured until #2) | L | High. The MCP secret rotates per turn (`mcp_turn_end`), the system prompt and settings are fixed per process, cost accounting assumes one run per process, and local turns pin their settings file. Each warm thread costs about 300 MB. Do this only if #2 shows start time matters. | `src/runner.rs`, `src/app.rs` |
| 8 | Shared MCP pool for the user's stdio servers (jcode's approach): the app starts each one once and proxies it over HTTP | Same as #6 without losing the tools | L | Pooled servers can mix sessions' state and cwd | new module, `src/runner.rs` |

**Already done (nothing to gain):**
- Idle hibernation: the CLI exits after every turn and the next turn resumes it.
- Shared app MCP server: one in-process HTTP endpoint, `/mcp/{key}`.
- Release profile: opt-level 3, thin LTO, strip.
- The app process itself is 32 MB private, so an allocator swap is not worth doing.

**Rejected:**
- *Warm pre-started CLI pool.* Every spawn bakes in the cwd, model, resume id, settings file and per-turn MCP secret, so
  a generic warm process can't take on a turn.
- *Lazy UI loading.* The whole UI is 250 KB of JS and 58 KB of CSS.

**Things we can't change (they live in the Claude Code CLI):**
- About 300 MB WS / 560 MB commit per process.
- Re-parsing the full transcript on every resume.
- A bash shell-snapshot process per Bash tool call.
- Auto-compaction policy.
- No flag for the API's programmatic tool calling (§4.0).

## 4. Programmatic tool calling and the `batch` tool

### 4.0 Anthropic's programmatic tool calling (PTC): does it apply?

From platform.claude.com docs (programmatic-tool-calling, code-execution-tool), read 2026-12-02:
- It needs the code execution tool `code_execution_20260120` or later (`20260521` adds a 90 s per-cell limit). No beta
  header is needed.
- Tools opt in with `allowed_callers: ["code_execution_20260120"]`. The default is `["direct"]`.
- Supported on current Opus, Sonnet, Haiku 5.x and Fable models. Haiku 4.5 is not supported.
- Not callable from code: MCP-connector tools and the computer and browser toolsets. `strict: true` is not supported.
- A paused call times out after about 4 min. The sandbox has no internet. It is not ZDR-eligible.
- Billed as code execution: free alongside the newer web search/fetch tools, otherwise container time after a monthly
  free allowance.

**Where it could apply in this app: nowhere today.**
- `src/` makes no direct Messages API calls to the cloud. Every thread, local-model threads included, runs the Claude
  Code CLI. The only `/v1/messages` call is the local-server speed test (`src/local_setup.rs:918`).
- The Claude Code CLI reference and settings pages document no flag or setting for PTC.

Ranked options:

| Option | Gain | Effort | Risk | Files |
|---|---|---|---|---|
| A. **`batch` tool** (§4.1, chosen) | N app read calls → 1 round trip, for every model and backend | M | Low (gates reused) | `src/mcp.rs`, `ui/app.js`, `src/app.rs` |
| B. **Prompt guidance**: add a line to the appended system prompt asking agents to put independent reads and greps in one shell script or in parallel tool calls in one message | Fewer round trips for shell work. Zero code, but it is advice, not enforced. | S | None | prompt text in `src/app.rs` |
| C. PTC in a future direct-API backend | The full PTC win (loops and filtering in the sandbox, results kept out of the context) | L | High: no MCP-connector tools, not ZDR, container cost, and a second harness to keep safe | new backend |

### 4.1 `batch` tool: design (buildable)

**Name:** `batch`. Agents see it as `mcp__app__batch`. It is offered to every session (it goes in `ui_tools()`).

**Status.** Built (S1, S2, S3). `batch` is in the MCP tool list: `MCP_TOOL_ALLOWLIST` and `ui_tools()` in `src/mcp.rs`. The UI shows it as a call list (`ui/app.js`), and `efficiency_report` reports `batch.calls` and `batch.inner_calls` (since the app started).

**Input schema**
```json
{
  "type": "object",
  "required": ["calls"],
  "properties": {
    "calls": {
      "type": "array", "minItems": 1, "maxItems": 10,
      "items": {
        "type": "object", "required": ["tool"],
        "properties": {
          "tool": {"type": "string", "enum": ["<BATCHABLE, see below>"]},
          "arguments": {"type": "object", "description": "same arguments as calling the tool directly"},
          "id": {"type": "string", "maxLength": 40, "description": "optional label echoed in the result"}
        }
      }
    },
    "mode": {"type": "string", "enum": ["parallel", "sequential"], "default": "parallel"},
    "stop_on_error": {"type": "boolean", "default": false, "description": "sequential only: skip the rest after the first error"}
  }
}
```
Description text: "Run up to 10 read-only app tools in one call (parallel by default). Each call is checked exactly as
if made directly. Tools that change anything, wait for the user, or need approval can't be batched: call them
directly."

**Output.** One text block. The first line is a header such as `batch: 4 calls, 3 ok, 1 error, 812 ms`. After it
comes a JSON array of `{"id", "tool", "ok": bool, "result" | "error", "ms"}` objects, in input order.

The tool sets `isError: true` only when the batch as a whole is invalid:
- the input fails the schema;
- there are more than 10 calls;
- the arguments are too large;
- a nested `batch` call is present (that last case is refused).

When a single call fails, its error goes in that call's entry and the batch result is still `isError: false`.

**Limits (constants in `mcp.rs`)**
- `BATCH_MAX_CALLS = 10`.
- Serialized `calls` at most 16 KB.
- Each call's result cut to 8 KB, with a "...[truncated]" marker, by `cut_result` itself (redacted before the cut).
- Total output at most 48 KB. Calls past the limit get `"error": "output budget used up"`.
- 20 s per call (`tokio::time::timeout`) and 60 s for the whole batch. A call that runs out of time gets
  `"error": "timed out"`. Read tools have no side effects, so dropping their futures is safe.

**Which tools can be batched.** A reviewed constant, `BATCHABLE`. Version 1 is read-only only:
`list_sessions, list_needs_you, usage_status, list_threads, read_thread, timing_report, efficiency_report,
list_past_sessions, read_past_session, past_user_messages, list_lines, list_approved, list_workspaces,
workspace_status`.

The builder must read each tool's arm in `call()` and drop any that writes state, emits a user-visible event, waits, or
spends. If a tool is doubtful, leave it out.

**Never batchable** (constant `NEVER_BATCH`, checked by a test): `approve`, `ask_user`, `request_setting_change`,
`request_user_action`, `wait_for_threads`, `spawn_thread`, `send_to_thread`, `stop_thread`, `resolve_thread`,
`configure_thread`, `run_approved`, `queue_item`, `report_payment`, `complete_item`, `local_ai_request`,
`create_workspace`, `message_orchestrator`, `message_session`, `message_workspace`, `tell_user`, `reserve_capacity`,
`release_capacity`, `batch`. Any tool not in `BATCHABLE` is refused in any case. The never list exists so that a later
edit to `BATCHABLE` can't quietly add a gate tool.

**Gates: a batch must never bypass one.**
1. Refactor the session check at `handle` (mcp.rs:1276–1293) into
   `fn may_call(app, key, name) -> Result<(), String>`. Direct `tools/call` and every call inside a batch both go
   through it. It must be one function, not a copy.
2. Each call inside a batch goes through, in order:
   - the tool is in `BATCHABLE`;
   - `may_call(app, key, tool)`, so orchestrator-only, Command-only and setup-only tools stay where they belong;
   - the tool would appear in this session's `tools/list` (share one `session_tool_names(app, key)` helper with
     `tools/list`);
   - only then `call(app, key, tool, args)`, which keeps every gate inside the tool's own arm (`own_thread`, workspace
     scoping, and so on).
3. `approve` is never reachable from a batch. It is handled before `call()` in `handle` and is in `NEVER_BATCH`.
4. Watch the auto-allow: `App::approve` allows every `mcp__app__*` tool without asking (app.rs:2645), which means the
   batch itself is never prompted. That is safe only because everything it can reach is read-only and per-session
   gated. Note this in a comment beside `BATCHABLE`: adding a tool there that writes would let it skip the permission
   prompt in non-bypass modes.
5. Local-model threads use the same rules. They reach the app's MCP server through the same CLI, so `may_call` is the
   one place a future local-level limit on app tools must go. Batch then inherits it.

**Local harness.** Nothing extra is needed for local threads. They run the Claude Code CLI against the local server and
get the same `--mcp-config`, so `mcp__app__batch` shows up in their tool list automatically. Small local models do
better with a worked example, so add one short example call to the tool description, for instance `list_threads` plus
two `read_thread` calls. Check that `--strict-mcp-config` and `--allowedTools` for local levels don't filter it out:
app tools are separate from `--tools`.

**Parallel vs sequential.**
- `parallel` uses `futures::future::join_all` over the per-call futures, each wrapped in `timeout`. The read arms only
  hold `store`/`hub` mutexes for a moment and do disk reads in `spawn_blocking`, so there is no lock held across an
  await. The builder should confirm this.
- `sequential` runs the calls in order and honors `stop_on_error`.

**UI and logs.**
- The CLI streams the call as an ordinary `tool_use` named `mcp__app__batch`, which `ui/app.js` already shows (through
  `toolName`). Add a small renderer: the collapsed header reads `batch · 4 calls (list_threads, read_thread ×2,
  usage_status)`, and expanding it shows one row per call with ok/error and ms, parsed from the result JSON.
- If the result doesn't parse as JSON, fall back to the plain text.
- Logs: record one line per inner call, the same way direct MCP calls are recorded (if they are), tagged with the batch
  and its index. Count batches and calls saved in `efficiency_report` so the gain can be seen.

**Tests** (in `mcp.rs` tests, using the existing `handle` harness at mcp.rs:1539)
1. `batch` is in `MCP_TOOL_ALLOWLIST` (now 53 entries), and `mcp_tool_set_is_exactly_the_allowlist` passes.
2. `BATCHABLE ⊆ MCP_TOOL_ALLOWLIST`, `BATCHABLE ∩ NEVER_BATCH = ∅`, and `approve` and `batch` are in `NEVER_BATCH`.
3. Two read calls in parallel return results in input order with `ok: true`.
4. A non-batchable tool inside a batch (for example `spawn_thread`) returns a per-call error, and nothing happens: no
   thread is created.
5. **Gate test:** a non-orchestrator thread batching an orchestrator-only read tool (for example `list_threads`) gets
   the same error text as calling it directly.
6. **Gate test:** a regular thread batching a Command-only tool (`list_workspaces`) is refused. A thread batching
   `local_ai_request` is refused (it is in the never list and setup-only).
7. **Gate test:** `read_thread` on another workspace's thread inside a batch is refused by `own_thread`.
8. Nested `batch` → `isError: true`. 11 calls → `isError: true`. 17 KB of arguments → `isError: true`.
9. A slow call times out at the per-call limit while the other calls still succeed. Use a test-only slow tool or a
   paused tokio clock.
10. Output budget: many large `read_past_session` results get cut, and the total stays at or under 48 KB.
11. `sequential` with `stop_on_error` skips the calls after the first error.
12. A local-backend thread's `tools/list` includes `batch`, and a batch from that thread obeys the same gates.

**Mutation checks** (the builder and the reviewer must each run these and report which they tried):
- M1: make the batch path skip `may_call` → tests 5 and 6 must fail.
- M2: add `spawn_thread` to `BATCHABLE` → tests 2 and 4 must fail.
- M3: make the batch path skip the `BATCHABLE` check → test 4 must fail.
- M4: drop `own_thread` from `read_thread` → test 7 must fail. This shows the batch reaches the tool's own gate.
- M5: remove the nested-batch refusal → test 8 must fail.

**Slice plan**
- **S1** (Opus, medium): touches `src/mcp.rs` only.
  - Refactor `may_call` and `session_tool_names`.
  - Add `BATCHABLE`, `NEVER_BATCH`, the `batch` tool definition and its executor.
  - Update the allowlist, add tests 1–12 and run M1–M5.
- **S2** (Sonnet, medium):
  - `ui/app.js`: the batch renderer.
  - Prompt text in `src/app.rs`: one line, "use `batch` for 2+ app read calls; put independent shell reads in one script
    or parallel tool calls". This also covers option B.
  - Count batches in `efficiency_report` in `src/mcp.rs`.
- **S3** (Sonnet, medium):
  - Add the tool to the docs (the MCP tool list in the design doc, and the README if it lists tools).
  - Run a hidden fake-CLI check in your own instance that a batch reaches the UI.
- Fresh Opus review per slice, logged in `docs/review-log-<area>.md`.
