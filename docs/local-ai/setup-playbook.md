# Local AI setup playbook (for the setup thread)

Shipped with the app. When the user says "set up local AI for me", the orchestrator spawns a **setup thread on
Claude** (not on a local model) with this file as its brief. Follow the steps in order and report each step in your
chat. Last revised 2026-12-01; runtime versions move monthly, so re-check §3 sources.

## 0. Rules for this thread

- **Your tools:** WebFetch, WebSearch and the app's own tools. You can't read or write local files and have no shell:
  the commands named below are what the app runs for you through `local_ai_request`, or what you ask the user about.
  Each WebFetch/WebSearch asks the user (manual mode). `detect_hardware` runs at once; every download, GPU run and
  server.toml write shows an approval card. Where a step needs something no tool gives you (a running process, a
  port, a performance counter), ask the user with `ask_user` instead.
- Never touch the user's screen: every process starts hidden (`CREATE_NO_WINDOW` / `Start-Process -WindowStyle Hidden`),
  no installers with GUIs. If something only ships as a GUI installer (LM Studio), stop and hand it to the user
  with `request_user_action`.
- Use the app tool `local_ai_request` for hardware detection (`detect_hardware`), writing `server.toml` (`server_toml`),
  every download (`download`) and every GPU run (`benchmark`, `cache_check`). Everything but `detect_hardware` puts an
  approval card on the user's Needs you list; the app downloads, checks the SHA-256 and runs things hidden only after they
  approve. Never download or run the GPU any other way (no curl, no Invoke-WebRequest, no llama-bench from Bash).
- Ask before **every** download: give `local_ai_request` the name, exact URL, size, licence and disk target. Only official
  sources: `github.com/ggml-org/llama.cpp/releases`, `github.com/ollama/ollama/releases`, the model publisher's own
  Hugging Face repo (or a well-known quantiser such as bartowski/unsloth if the publisher ships no GGUF). Verify
  SHA-256 against the Hugging Face LFS hash or the release checksum. Mismatch: delete the file and stop.
- Everything goes under `<ORCH_HOME>/local-ai/` (`bin/`, `models/`, `bench/`, `eval/`). Nothing goes on PATH, and
  nothing changes system-wide (no drivers, no services, no registry) without a separate `ask_user`.
- The server binds `127.0.0.1` only. The app settings are written through `request_setting_change`, which the user
  approves.
- GPU-heavy steps (benchmarks, eval) run only after the user says go. Tell them it takes N minutes and the
  GPU will be busy.
- Stop on two failed tries of the same step. Report what failed, then propose the next tier down.

## 1. Detect hardware (read-only, about 1 minute)

| What | Windows | Linux | macOS |
|---|---|---|---|
| OS / arch | `Get-CimInstance Win32_OperatingSystem` | `uname -a`, `/etc/os-release` | `sw_vers`, `uname -m` |
| RAM | `Win32_ComputerSystem.TotalPhysicalMemory` | `free -b` | `sysctl hw.memsize` |
| CPU cores | `Win32_Processor` (NumberOfCores, Name) | `lscpu` | `sysctl hw.perflevel0.physicalcpu` |
| GPU + VRAM | `Win32_VideoController` Name; VRAM from registry `HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-...}\*\HardwareInformation.qwMemorySize` (AdapterRAM caps at 4 GB); NVIDIA: `nvidia-smi --query-gpu=name,memory.total --format=csv` | `nvidia-smi`, `rocminfo`, `lspci` | Apple Silicon: unified memory = RAM |
| Free disk | `Get-PSDrive` | `df -h` | `df -h` |
| Existing runtimes | `ollama --version`, port checks 11434/1234/8080 (`Test-NetConnection 127.0.0.1 -Port`) | same | same |

`detect_hardware` reports OS, CPU, RAM and GPUs with VRAM. Ask the user whether they already run a local model server
(Ollama, LM Studio, llama.cpp) and, if so, offer to reuse it (skip to §5) before installing anything.

**GPU coexistence check (required).** Ask the user about other GPU users: apps that hold a model in VRAM, and other
local-AI apps that share the GPU lock folder (design doc §7.1). If one exists, don't start a second model server: (a) prefer sharing its server if it exposes
`/v1/messages` on loopback, else (b) agree a lock handshake with its owner via the orchestrator before any load or
benchmark. Only one model fits in 16 GB.

## 2. Pick the tier

"Fast memory" = VRAM on discrete GPUs, or about 70% of RAM on Apple Silicon or other unified memory.

| Tier | Fast memory | Default model (Dec 2026) | Context | Expected ceiling |
|---|---|---|---|---|
| T0 | <8 GB, or no supported GPU | none: tell the user local agents won't be useful; offer CPU-only gpt-oss-20b only if RAM ≥32 GB, read-only, and say it will be slow | 32k | L1 at best |
| T1 | 8-12 GB | gpt-oss-20b with MoE experts partly in RAM (`--n-cpu-moe`) | 32-48k | L1 |
| T2 | 16 GB | gpt-oss-20b (MXFP4, all on GPU) | 64k | L1-L2 |
| T3 | 24 GB | a 30-35B-A3B coder MoE at Q4_K_M | 64k | L2 |
| T4 | ≥32 GB / Mac ≥64 GB | largest coder MoE that fits at Q4 with 64k context | 64-128k | L2-L3 |

L-levels are the capability ladder (design doc §5). They are ceilings, not promises: the eval decides.
If the user asks for a specific model, use it, check that it fits (§4), and say so if it doesn't.

## 3. Pick the runtime

| GPU / OS | Default runtime | Why |
|---|---|---|
| NVIDIA, any OS | llama.cpp release build (CUDA) | Fastest, full flag control, `/v1/messages` built in |
| AMD, Windows | llama.cpp release build (**Vulkan**) | Measured on a 16 GB AMD card: ROCm decodes faster but cold-prefills 8k tokens in 23 s vs 8 s on Vulkan, and needs more VRAM. Claude Code is prefill-bound, so Vulkan wins |
| AMD, Linux | llama.cpp Vulkan, or HIP with ROCm ≥7 | Benchmark both |
| Intel Arc | llama.cpp Vulkan | |
| Apple Silicon | llama.cpp release build (Metal) | |
| User prefers one-click | Ollama (≥0.14 has `/v1/messages`) | Simpler, less control; set `OLLAMA_CONTEXT_LENGTH` ≥ 65536 |

Sources (checked 2026-12-01): Ollama Anthropic compatibility (v0.14.0, 2026-01-16; current 0.40.19, 2026-11-26);
llama.cpp `/v1/messages` (PR #17570, HF blog 2026-01-19); LM Studio 0.4.1 (2026-01-30); ROCm-vs-Vulkan notes for recent AMD cards
(llama.cpp discussions #15021 and #21043, glukhov.org 2026 guide).

## 4. Fit check (before downloading)

`need ≈ model file + KV cache + ~1.5 GB compute buffers`. KV per token ≈ `2 × layers_with_full_attention × kv_heads × head_dim ×
bytes` (+ sliding-window layers × window). Read `layers / kv_heads / head_dim / sliding_window / experts` from the model's
`config.json` on its HF page. If `need` > fast memory: (a) for MoE, move experts of some layers to RAM
(`--n-cpu-moe N`), (b) use a smaller quant (IQ4_XS, then IQ3_M), (c) cut context to 48k, in that order. Never
go below 48k context for Claude Code: its prompt alone is 15-25k tokens.

## 5. Download, install, start

1. `local_ai_request` action `download`: runtime zip (URL, size, SHA-256) to `bin/<version>/` with `extract: true`.
   The app verifies the hash, unzips it next to itself and records every file's hash. Only those files can be
   server.toml's `exe` or the benchmark's llama-bench.
2. `local_ai_request` action `download`: model GGUF (repo, file, size, licence, SHA-256) to `models/`.
3. Write `<ORCH_HOME>/local-ai/server.toml` with `local_ai_request` action `server_toml` (exe, args, idle_unload_s,
   games, health_path; lock_dir only if the user wants a GPU lock folder other than the shared default; see the design
   doc §7.1). The user approves the exact file. The app's supervisor starts the server from it,
   hidden, adding `--host 127.0.0.1 --port <random> --api-key <per-launch>` itself (never put those in args). Flags: `llama-server -m <gguf> --jinja -c 65536 -ngl 99 -fa on
   -ctk q8_0 -ctv q8_0 --cache-reuse 256 -np 1` (q8_0 KV is the default, not a tweak: it frees VRAM at no measurable cost).
   Prefer K-quants over IQ quants on Vulkan (the IQ kernels were the bottleneck in reports on recent AMD cards).
   (+ `--n-cpu-moe N` from §4). Ollama: `ollama serve` with `OLLAMA_HOST=127.0.0.1`.
4. The app's supervisor starts the server when a local turn needs it, checks `/health` and owns the process (design
   doc §7).

## 6. Benchmark (GPU-heavy: only after go)

- `local_ai_request` action `benchmark` (exe = llama-bench under `bin/`, gguf, extra e.g. `["-ncmoe","N"]`); it runs
  `llama-bench -m <gguf> -p 512,4096,16384 -n 128 -fa 1 -o json` hidden after the user approves. Record prefill (pp) and generation (tg) tok/s.
- Cache check: `local_ai_request` action `cache_check` (port, key, model, a 20k-token prompt) sends it twice through `/v1/messages`. The second time-to-first-token must be
  <15% of the first. If not, caching is broken: check `CLAUDE_CODE_ATTRIBUTION_HEADER=0` and that the server reuses
  the cache (`--cache-reuse`; for sliding-window models also try `--swa-full`).
- Spill check: ask the user to watch Task Manager's "Shared GPU memory" during load. If it grows, VRAM is spilling into
  RAM (silent and very slow): cut context or offload one more expert layer.
- Report the numbers in your chat. If 20k-token TTFT uncached is over 60 s, warn the user that local turns will feel
  slow.

## 7. Write the app settings

`request_setting_change` for: local enabled, endpoint URL, model name (plus context size and the measured tok/s), and
local slots N (run the §10 parallel sweep if the user wants several local threads at once; default 1). The user approves each. The token stays empty for
loopback llama.cpp; for Ollama it is the literal `ollama`.

## 8. Capability eval

Run the built-in eval (design doc §5) against the new model. It assigns L0-L3. Report the level, per-task results
and timings. The model starts at **L1 (read-only)** until the eval says otherwise, and at L1 regardless if the
model is marked "uncensored/abliterated" until the user confirms the higher level.

## 9. Report to the user

Five lines: hardware → tier, runtime + version, model + quant + size, speed (pp/tg, cached TTFT), earned level and what
the orchestrator will now send to it. Then one line on how to undo it: stop the server in Settings → Local and delete
`<ORCH_HOME>/local-ai/`.

## 10. Efficiencymaxx (optional, advanced users, on request only)

For users who want the last 20-50%. Each item: measure before and after, keep only wins, and log every try.
- Build llama.cpp from source for the exact GPU (CUDA arch / `GGML_HIP` with `AMDGPU_TARGETS=<the card's gfx id>` / `GGML_VULKAN`).
  Benchmark HIP against Vulkan on the user's card.
- Expert placement with `-ot "<regex>=CPU"`: offload the layers whose experts are cheapest to run on CPU, not just the
  first N. In looped or weight-shared models, keep the repeated layers on GPU.
- KV cache quant `-ctk q8_0 -ctv q8_0` (needs flash attention). Buys context or room for more layers on GPU.
- Batch tuning: sweep `-b {2048,4096}` × `-ub {256,512,1024,2048}` and `-t` {physical cores, cores-2}.
  Prefill is what matters for Claude Code.
- Speculative decoding: for models with an MTP head, `--spec-type draft-mtp --spec-draft-n-max 2` (measured 21.6 → 39
  tok/s on a 27B dense on a 16 GB AMD card). Otherwise use a same-tokenizer draft model (`-md`). Keep it only if tg improves by more than 15% at temp 0.6.
- Use a KLD quality gate for any requant (reject above ~0.04 against Q8_0/BF16 logits).
- Slots: `--slot-save-path` to persist the system-prompt KV across server restarts.
- Tuning loop: a script tries one change at a time from a `grid.toml`, runs §6 plus a 3-task eval smoke test, and
  keeps the change only if pp or tg improves by more than 5% and the smoke test still passes. It writes `best.toml`.
- Gaming-aware supervisor: unload when another process uses over 2 GB of VRAM or over 15% of the GPU (design doc §7).

### 10.1 Parallel sweep (several local threads at once)

- Flags: `-np N` slots, continuous batching (`-cb`; on by default in recent builds, so check `--help`), and `--kv-unified`
  if the build has it. Without it, `-c` is split evenly (each slot gets `c/N`). With it, all slots share one pool of `c`
  tokens, which suits agents that are rarely all at full depth at once. Start unified, with `-c` = N x the per-slot target.
- KV budget: measure it. Take free VRAM after the weights, compute buffers and the desktop are loaded; that is what is
  left for KV. Cost per token depends on the model (roughly 17 KB at q8_0 and 9 KB at q4_0 for a mid-size MoE's global
  layers). Sliding-window layers cost a fixed amount per slot whatever the context, which is the saving on SWA models.
- Sweep N in {1, 2, 3, 4} x per-slot context in {32k, 48k, 64k} x KV type {q8_0, q4_0}. For each cell that fits, record
  per-stream decode tok/s and aggregate tok/s with all N streams busy. Keep the largest N whose per-stream speed stays
  usable (the user's floor, for example 15 tok/s) and whose aggregate beats N-1. MoE batching gains less than dense,
  because more streams touch more distinct expert weights, and CPU-side experts cap the gain.
- Prefill is shared: one stream's cold long prefill slows every other stream while it runs. Stagger thread starts.
  q4_0 KV needs the quality check from the list above.
- Slot affinity and prefix cache: llama-server routes each request to the slot whose cached prompt matches best
  (`--slot-prompt-similarity`; check the default), so a thread normally keeps its slot. `--cache-reuse 256` keeps each
  slot's prefix warm. If the sweep shows threads stealing each other's slots, pin thread -> `id_slot` where the client
  can pass it, or save and restore slots per thread via `/slots`.
- App side (design doc section 7): `local_slots = N`. A local turn waits for a free slot; extra threads queue
  ("queued: local 2/2 busy") and never move to the cloud silently.

### 10.2 Model slot

The default model sits in a swappable slot. Criteria, in order: (1) instruction following and reliable tool calls over
15+ step runs (the L2/L3 eval), (2) fits the card with at least 48k context per slot, (3) coding quality, (4) speed.
Slots: the default; an optional swap (for example an uncensored fine-tune, which must pass the eval first, see design
doc 5.4); an A/B candidate to run head-to-head on the eval; and a fallback with the best-proven llama.cpp tool-call
path, used if the default loops or fails L3. Candidates are in `model-research.md`. Swapping a slot re-runs the runtime
check (section 3), quant/KLD, the `-ot` layout from the new config, the tuning loop and the capability eval.
