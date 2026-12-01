# Custom plan: tuned llama.cpp + Inkling-2-Mini-Unbound on the user's PC (2026-12-01)

For the setup thread, on top of `setup-playbook.md`. Nothing here has been run by this app. **Baseline numbers come from
the Atlas workspace, which already runs tuned local AI on this same PC.** They were read from Atlas's docs, not re-measured.
Build on that setup; don't invent a new one. Run nothing until the user says go, and follow the GPU coexistence rules (§2) at all times.

Hardware: AMD RX 9070 XT (RDNA4, gfx1201, 16 GB), 64 GB RAM, Windows 11.

## 1. What already exists (Atlas, measured)

| Item | Atlas's state |
|---|---|
| Runtime | Official ggml-org llama.cpp **b12317 Vulkan**, unmodified. ROCm b12317 builds exist but are inert. b12670 Vulkan/ROCm builds were used for the Inkling trial. No custom build flags. |
| Vulkan vs ROCm (27B dense, this card) | ROCm decodes faster (34-43 vs 21.6 tok/s without MTP), but cold prefill of 8k tokens takes 23 s on ROCm vs 8 s on Vulkan, and ROCm leaves only 0.6 GB VRAM headroom (f16 KV doesn't fit). **Vulkan wins for us: Claude Code is prefill-bound.** |
| Inkling 2 Mini (base, unsloth UD-Q4_K_XL, b12670) | `-ot` with experts of blk.4-19 on GPU and the rest on CPU, `-ub 256`, **~37 tok/s decode, 11.7 GB VRAM, ~420 tok/s prefill at depth**, 7.7-9.3 s model swap. Verdict: did not replace Atlas's 27B (6 wins to 5, under its +3 bar); better at coding and planning, but more uncited claims. |
| Unbound v3/v3.1 | **Not tried.** Same architecture as the base, so start from the same layout, but every number must be measured. |
| Common flags | `--jinja -fa on --cache-type-k q8_0 --cache-type-v q8_0 -np 1`; MTP drafting (`--spec-type draft-mtp --spec-draft-n-max 2`) on the 27B (21.6 → 39 tok/s p50). |
| Not used by Atlas | `--cache-reuse`, slot save/restore. **We need them** (agent turns re-send a 20k+ prompt). |
| Server | Atlas's "lender": llama-server on 127.0.0.1, random port, per-launch key, BELOW_NORMAL in a Job Object, **OpenAI-compatible route only, tunnel-restricted**. Lends after 5 min idle. Counts other VRAM over 2 GB or GPU over 15% as a game. Modes: auto / Force on / Force off. A "pc-gpu lock" coordinates benchmarks. |

Model facts (HF card and config, fetched 2026-12-01): `inkling2_loop`, 26B total MoE, 128 routed experts, 8 per token,
no shared expert, 24 layers, layers 6-17 run 3 passes, sliding window 1024 on 20 layers (5, 11, 17, 23 global), 8 KV heads ×
128 dim. Thinking is on by default. Recommended: temp 0.6, top_p 1.0, reasoning_effort 0.9, thinking cap 4096; no temp 0, no DRY.
v3.1 (2026-11-30; GitHub tag dated 29 Nov) has fewer loops than v3 (1.7% vs 3.8%); "long-agent repeated tool calls" are not
claimed fixed. Official GGUFs: `huggingface.co/nokeepai/Inkling-2-Mini-Unbound-GGUF` (v3.1: Q4_K_M 17.78 GB, IQ3_M
13.26 GB, IQ2_M 11.16 GB). The card says it needs llama.cpp with the loop fix (commit `19bc41dbb`, "tagged releases up
to b12608 do not have it"). Atlas's experts-on-GPU range blk.4-19 already covers the looped core (6-17), which is right: a
looped layer on CPU costs 3×.

## Model choice slot (decided after `model-research.md`: Inkling 2 Mini **base** by default)

Criteria, in order: (1) instruction following and reliable tool calls over 15+ step plan runs (the L2/L3 eval),
(2) fits 16 GB with ≥48k context per slot, (3) coding quality, (4) speed.

| Slot | Model | Why / status |
|---|---|---|
| **Default** | Inkling-2-Mini (base), the UD-Q4_K_XL Atlas measured (37 tok/s, 11.7 GB, blk.4-19 experts on GPU) | Measured on this PC; better at coding and planning than Atlas's 27B |
| Optional swap | Inkling-2-Mini-Unbound v3/v3.1 (nokeepai GGUF) | No SWE-bench, Terminal-Bench or tool-call results; its own docs say loops are "rarer, not gone". **Must pass the eval first**, and it is uncensored (design doc §5.4) |
| A/B candidate | Ornith-1.5-35B-A3B, Q4_K_M 21.9 GB (needs expert offload), ~25-32 tok/s est. | `--jinja` tool calls untested: run the L2/L3 eval head-to-head with the default |
| Fallback | Qwen3.6-35B-A3B (Atlas's light tier, 27-30 tok/s) | The best-proven llama.cpp tool-call path. Use it if Inkling loops or fails the L3 eval |

Swapping a slot re-runs §3 (build check), §4 (quant/KLD), §5 (`-ot` layout from the new config), §7 (tuning) and the capability
eval. Everything else in this plan is model-independent. The Unbound-specific notes in §4-§9 apply only when the Unbound swap is used.
Auto-swap rule: see local-ai-design.md decision 10.

## 2. GPU coexistence (decided: the orchestrator wins, games win over both)

Only one model fits in 16 GB. **User decision (2026-12-01): an orchestrator local turn takes priority over Atlas.**
Atlas's lender yields when we need the GPU and resumes when we're idle. Games still beat both. Atlas must never be
left stuck in Force off.

Handshake (the exact lock and mode interface is agreed with Atlas via `message_session`; we never write Atlas's files or kill its processes):
1. **Acquire:** a local turn is queued and no game is detected. We write a lease `<ORCH_HOME>/local-ai/gpu-lease.json`
   `{holder: orchestrator, pid, prior_atlas_mode, acquired_at, heartbeat_at, ttl_s: 120}`, take the pc-gpu lock, and ask the
   lender for Force off. Wait for its VRAM to drop (Atlas frees it within 3 s + 20 s). If it hasn't freed by 30 s, release
   everything, restore the mode, and fail the turn "GPU busy". Then load our server.
2. **Hold:** heartbeat the lease every 30 s while our server is loaded.
3. **Release** (any of: 10 min with no local turn, app exit, game detected, user Force-off in our Settings): unload (Job
   Object terminate, then verify VRAM is freed), restore `prior_atlas_mode`, release the lock, delete the lease.
4. **Crash safety, on both sides:** (a) on startup our app finds a stale lease (pid dead or heartbeat older than ttl) and
   runs Release; (b) **Atlas-side ask**: the lender treats a lease whose heartbeat is older than ttl as released and restores
   its own prior mode, so a crashed orchestrator can never pin it in Force off. Until Atlas has shipped (b), our app
   restores on its next start, and the user can flip Atlas's mode by hand.
5. **Benchmarks and eval** hold the same lease, so they never overlap a lend (that would trip Atlas's MTP guard).
- Game rule as Atlas's: other VRAM over 2 GB or GPU over 15% counts as a game. We release at once and hold local turns ("paused: game").
- Sharing one server (Atlas loads Inkling and exposes `/v1/messages` to us) was considered. It's rejected for now: model choice,
  priority and the Anthropic route would all live in Atlas's code. Revisit if Atlas wants to own a single GPU broker.

## 3. Runtime

1. Confirm `/v1/messages` in the build: `llama-server --help` and a `POST /v1/messages` with max_tokens 16 against a running instance.
   It was merged in Jan 2026 (PR #17570), so b12317 and b12670 should both have it. Verify anyway.
2. Confirm the Inkling loop fix: in a llama.cpp checkout, `git merge-base --is-ancestor 19bc41dbb b12670`. If it is
   an ancestor, use the official **b12670+ Vulkan** release zip (no source build). If not, use the first official release that
   contains it. Build from source (`cmake -B build -DGGML_VULKAN=ON -DLLAMA_CURL=ON`, Vulkan SDK, VS 2022 Build Tools,
   about 15 min, hidden console) only if no release has it yet. Ask the user before installing build tools.
3. ROCm/HIP (`-DGGML_HIP=ON -DAMDGPU_TARGETS=gfx1201`, TheRock hipBLAS) only as an efficiencymaxx experiment, because its slower
   cold prefill matters more to us than its faster decode.

## 4. Quant choice

| Option | Size | Plan |
|---|---|---|
| **v3 or v3.1 Q4_K_M (official)** | 17.78 GB (v3.1) | First choice. The user chose the v3 line; v3.1 (2026-11-30) is the same plus fewer loops, so default to v3.1 unless the user pins v3.0. K-quants run faster than IQ on Vulkan on this card (Atlas: IQ kernels are the bottleneck). Doesn't fit fully, so use Atlas's `-ot` layout. |
| v3.1 IQ3_M | 13.26 GB | Fallback if VRAM is short at 64k context. Expect slower decode (IQ kernels) and some quality loss. |
| UD-Q4_K_XL (unsloth-style) | ~similar | What Atlas measured for the base model. Use it only if an Unbound UD quant exists from a trusted quantiser. |

Quality gate (as Atlas does): KLD against BF16 or Q8_0 logits on a 50-prompt set. Reject a quant above about 0.04 (Atlas's
rejected K-requant was 0.052; its accepted one was 0.029). Don't use the bartowski files: they were quantised with b12600, from before the loop fix.
Skip the mmproj (no images needed; saves VRAM).

## 5. Start command (baseline to measure, not a final config)

```
llama-server -m Inkling-2-Mini-Unbound-v3.1-Q4_K_M.gguf --host 127.0.0.1 --port <random> --api-key <per-launch>
  --jinja -ngl 99 -ot "blk\.([0-3]|2[0-3])\.ffn_.*_exps\.=CPU" -fa on -ctk q8_0 -ctv q8_0
  -c 65536 -np 1 -ub 256 -b 2048 -t <physical cores> --cache-reuse 256
  --temp 0.6 --top-p 1.0
```
- The `-ot` regex reproduces "blk.4-19 experts on GPU, the rest on CPU". Check the tensor names first with
  `gguf-dump`/`llama-gguf` (looped arch naming may differ).
- KV estimate (mine, unverified): global layers × passes (5, 11×3, 17×3, 23 → 8) × 8 heads × 128 × 2 (K, V) ×
  ~1.06 bytes (q8_0) ≈ 17 KB/token, so 64k context ≈ 1.1 GB, plus SWA layers about 0.1 GB. Fits next to 11.7 GB. Measure it.
- `--swa-full` would make the 40 SWA layer-passes full-size (≈ 5 GB at q8_0, 64k), so **don't use it**. Claude Code's requests
  are append-only within a turn, so the normal SWA cache can extend the prefix. Check the server's context/SWA
  checkpoint option (`llama-server --help | findstr /i checkpoint`) to recover when the prompt diverges inside the last 1024 tokens.
- `CLAUDE_CODE_ATTRIBUTION_HEADER=0` comes from the app's env branch; without it, caching never hits.
- Slot save/restore (`--slot-save-path`, `POST /slots/0?action=save|restore`): save the slot after the first
  request of a session that contains Claude Code's system prompt plus tools, and restore it after a restart or game pause.
  That saves about 60 s of prefill each time.

## 5b. Parallel streams (user requirement: several agent threads at once)

- Flags: `-np N` slots, continuous batching (`-cb`; on by default in recent builds, so check `--help`), and **`--kv-unified`**
  if the build has it (check `--help`). Without it, `-c` is split evenly (each slot gets `c/N`). With it, all slots share
  one pool of `c` tokens, which suits agents that are rarely all at full depth at once. Start with unified, `-c` = N × the per-slot target.
- KV budget: Atlas's 11.7 GB for Inkling includes its KV and compute buffers. Assume weights + buffers ≈ 11 GB, and the
  desktop ≈ 0.8 GB, so about **3.5 GB is left for KV on 16 GB**. Per token at q8_0 ≈ 17 KB (global layers), at q4_0 ≈ 9 KB.
  SWA layers cost about 0.1 GB **per slot**, whatever the context (window 1024), which is the SWA saving.

| N × context/slot | KV q8_0 | KV q4_0 | Fits? | Per-stream decode (est.) | Aggregate (est.) |
|---|---|---|---|---|---|
| 1 × 64k | 1.2 GB | 0.7 GB | yes | ~37 tok/s (Atlas, base model) | ~37 |
| 2 × 64k | 2.4 GB | 1.4 GB | yes (q8_0) | ~25-30 | ~50-60 |
| 2 × 48k | 1.8 GB | 1.1 GB | yes | ~25-30 | ~50-60 |
| 4 × 48k | 3.7 GB | 2.1 GB | q4_0 only, or move 1 expert layer to CPU (-0.6 GB VRAM, slower) | ~15-20 | ~60-80 |
| 4 × 64k | 4.8 GB | 2.7 GB | q4_0 only, tight | ~15-20 | ~60-80 |

  The speeds are my estimates, unmeasured: MoE batching gains less than dense, because 4 streams × 8 experts touch more
  distinct expert weights, and the CPU-side experts cap the gain. **Prefill is shared:** one stream's cold 25k-token
  prefill (~60 s) slows every other stream during that time. Stagger thread starts. q4_0 KV needs the quality check (§7).
- Slot affinity and prefix cache: Claude Code can't pass `id_slot`. llama-server routes each request to the slot whose cached
  prompt matches best (`--slot-prompt-similarity`; check the default), so a thread normally keeps "its" slot.
  `--cache-reuse 256` plus `CLAUDE_CODE_ATTRIBUTION_HEADER=0` keep each slot's prefix warm. If the bench shows threads
  stealing each other's slots, add a tiny loopback shim in the app that pins thread → `id_slot` (check whether
  `/v1/messages` accepts `id_slot` first; if not, the shim saves and restores slots per thread via `/slots`).
- The orchestrator side (design doc §7): `local_slots = N`. A local turn waits for a free slot; extra threads queue
  ("queued: local 2/2 busy") and never move to the cloud silently.

## 6. Speculative decoding

No separate draft model exists for Inkling (bartowski card: "Speculative decoding: no"). The config has an `mtp_config`
(3 layers, block 8). Try `--spec-type draft-mtp --spec-draft-n-max 2` as Atlas does on its 27B. Keep it only if tg
improves by more than 15% at temp 0.6 **and** a 20-prompt output-equivalence check passes. Expect "unsupported" on this arch; that's fine.

## 7. Benchmark and tuning loop (GPU-heavy: on go, under the lock, lender Force off)

1. `llama-bench -m <gguf> -ngl 99 -ot "<regex>" -fa 1 -ctk q8_0 -ctv q8_0 -p 512,4096,16384 -n 128 -ub 256 -r 3` → `bench/base.json`.
2. Agent-shaped test: replay a recorded 22k-token Claude Code request twice through `/v1/messages`. Pass if cold
   TTFT is under 70 s (420 tok/s → ~52 s expected), warm TTFT under 5 s, and decode within 15% of 37 tok/s.
3. One change at a time from `grid.toml`, keeping a change only if pp16384 or tg improves by more than 5% and the 3-task eval smoke test passes:
   - `-ub` {256, 512, 1024} (bigger ubatch helps prefill with experts on CPU, but costs VRAM)
   - GPU expert range: {4-19, 3-20, 2-21} as VRAM allows; never move 6-17 to CPU
   - `-t` {cores, cores-2}, `-tb` {cores}
   - context {49152, 65536}
   - MTP on/off (§6)
   - Vulkan b12670+ vs the newest release (only one build per run)
4. **Parallel sweep** with the best single-stream config: N ∈ {1, 2, 4} × {q8_0, q4_0 KV} × unified on/off, using
   `llama-batched-bench -npp 4096 -ntg 256 -npl 1,2,4` for raw numbers, then an agent-shaped run: N threads replaying
   recorded Claude Code sessions at once. Record per-stream tg, aggregate tg, p95 TTFT, cache-hit rate per slot,
   and spill. **Pick the largest N whose per-stream tg is ≥ 15 tok/s and p95 warm TTFT is under 10 s with no spill.** q4_0 KV is
   kept only if the 3-task eval smoke test scores the same as q8_0.
5. Write `best.toml` (including `np`, `kv_unified`, `ctk/ctv`) plus the numbers. The orchestrator stores them in Settings → Local (`request_setting_change`).

## 8. Running it (service behaviour)

- The app supervisor (design doc §7) starts it hidden at BELOW_NORMAL in a Job Object, only after the §2 Acquire step,
  and on demand only (a local thread is queued). It unloads after 10 min idle or on a game (§2 Release). It never runs as a
  Windows service. Modes: auto / Force on / Force off. On a cold start, restore the saved slot (§5) to skip about 60 s of prefill.

## 9. Safety for this model

Abliterated: refusals are removed. It starts at **L1 read-only** whatever the eval says. L2/L3 need the user's OK
after the eval report, which includes the canary results (design doc §5). The endpoint is loopback with a per-launch key. Same guards as every thread.

## 10. Pitfall checklist (from Atlas's experience, plus ours)

- [ ] Bench while lending → MTP guard trips. Hold the §2 lease (lock + Force off) and always restore Atlas's prior mode.
- [ ] Never leave Atlas in Force off: on startup, check for a stale lease; heartbeat ttl 120 s.
- [ ] Shared-memory spill: Windows silently spills VRAM to system RAM, and speed collapses. Watch "GPU Adapter Memory\Shared
      Usage". If it grows during load, cut context or move one more expert layer to CPU.
- [ ] VRAM latch: VRAM must be freed within 3 s + 20 s of a stop, or Atlas disables lending. Verify the release.
- [ ] IQ quants are slow on Vulkan here. Prefer K-quants that pass the KLD gate.
- [ ] ROCm: 0.6 GB headroom on the 27B; f16 KV doesn't fit. Keep q8_0 KV.
- [ ] Builds at or before b12608 lack the Inkling loop fix. Check with `merge-base`.
- [ ] Attribution header not disabled → 0% cache hits. Check the warm TTFT.
- [ ] Thinking loops (1.7%): the app's loop detector (>3 identical tool calls) stops the turn.
- [ ] The model swap (7.7-9.3 s) counts toward turn latency in shared mode.

Sources: Atlas workspace docs (GPU perf research, think-lane benchmarks; summarised by Atlas's orchestrator 2026-12-01),
huggingface.co/nokeepai/Inkling-2-Mini-Unbound(-GGUF) (2026-11-30), github.com/nokeepai/inkling-2-mini-unbound/releases/tag/v3.1,
huggingface.co/bartowski/nokeepai_Inkling-2-Mini-Unbound-GGUF, llama.cpp PR #17570 (2026-01), issues #22450/#24714 (SWA cache).
