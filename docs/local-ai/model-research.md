# Local model research: better than Inkling-2-Mini-Unbound for agentic coding?

Date: 2026-12-01. Research only (web search/fetch); nothing downloaded or run.

**Data quality warning:** almost every number below is vendor-claimed or from secondary blogs (several look machine-generated and disagree with each other). Harnesses differ between rows, so rows are NOT strictly comparable. Tok/s figures are my estimates unless marked "measured".

**Use case (added by the user mid-research):** the local model mostly EXECUTES prebuilt plans written by Claude (exact files, steps, test commands), with 2-4 parallel streams (`llama-server -np 2-4`). So the weighting is: reliable tool calling over long multi-step runs, instruction following and code-edit accuracy, above open-ended planning/reasoning; and throughput under parallel slots.

## TL;DR
- **Keep Inkling-2-Mini as the default worker.** No candidate is clearly better. The closest rival (Ornith-1.5-35B-A3B) claims about equal SWE-bench Verified and a lower Terminal-Bench, and would be slower and heavier on this PC.
- **Unbound vs base:** for plan execution, the abliteration buys nothing unless the tasks need uncensored output. Unbound has never been run on a tool-calling benchmark and its own docs admit residual loops and temperature sensitivity. Prefer base Inkling-2-Mini (or Unbound only if refusals are a problem) for the worker.
- **One cheap A/B worth doing:** Ornith-1.5-35B-A3B Q4_K_M (MIT, ~22 GB) against Inkling on 3-5 real worker tasks.
- Confidence: medium-low. The evidence is vendor numbers, and no independent agentic benchmark on this hardware exists.

## Parallel slots (-np 2-4): what to expect
- llama.cpp splits `-c` across slots (each slot gets c/np context), so for 4 slots at 32K each you need `-c 131072`. KV cost matters: Inkling uses SWA 1024 on most layers, so its KV cache is small and scales well to more slots. This is a real advantage over full-attention models (Qwen3.6, Ornith, Qwen3.8-Flash-Next hybrids may also be KV-light; unverified).
- Decode is memory-bandwidth-bound; with small-active MoE, batching 2-4 sequences mostly reads the same weights, but different slots route to different experts, so the union of touched experts grows and CPU-offloaded experts get hit harder. Expect aggregate throughput to rise (roughly 1.5-2.5x at 4 slots) while per-slot speed drops (roughly 40-60% of single-stream). These are my estimates, not measurements.
- The model with more experts on GPU (Inkling: blk.4-19 on GPU, 11.7 GB) degrades more gracefully than a `--cpu-moe` setup (Qwen3.6, Ornith), where all expert reads go over system RAM bandwidth. This favors Inkling for parallel work. Worth a measured test of `-np 4` before committing.
- Tip: use `--cache-reuse` / prompt caching so the shared Claude-written plan prefix is not re-prefilled per slot.

## Baseline: Inkling 2 Mini (Thinking Machines)
- 26.4B total, ~3.4B active, looped MoE (`inkling2_loop` arch in llama.cpp), 128 experts / 8 active, 24 layers, SWA 1024. Apache 2.0 (+ acceptable-use policy).
- Vendor-claimed (MarkTechPost, Crewmark, Atomic Agent summaries of the model card): SWE-bench Verified **79.2** (bash-only), SWE-bench Pro v2 Hard 77.9, Terminal-Bench v2.1 **71.6** (Qwen3.8-27B: 73.0), Artificial Analysis Intelligence Index 20.1 (tied with Qwen3.8-27B). No independent reproduction found. A bash-only SWE-bench score is a good proxy for "execute steps with shell + edit".
- Measured here: UD-Q4_K_XL, blk.4-19 experts on GPU: ~37 tok/s decode, ~420 tok/s prefill, 11.7 GB VRAM.

### Unbound v3.1 (nokeepai)
- Method: v1 = direct refusal-direction weight edit; v2 = fine-tune on own best answers; v3/v3.1 = "Prime" LoRA trained by RL on harmless tasks only, merged. Apache 2.0.
- Author-reported (GitHub README / GGUF card): public coding/math/knowledge benchmarks are "within about 2 points" of base, no accuracy gain claimed. Small samples (HumanEval n=50: 98% vs original 100%; GSM8K n=100: 96% vs 97%; "debug tasks solved" 100% vs 80% for the original, tiny sample). KL drift vs base 0.0535, top-token agreement 93.8%. **No SWE-bench, Terminal-Bench, LiveCodeBench or BFCL numbers for Unbound exist.**
- Agent-loop tests (author's own): 0/20 sessions with repeated identical tool calls at temp 0.6; at temp 1.0 v3 had 8.8% stale tool-call repeats. "Loops are rarer, not gone." Do not use temp 0 or DRY sampling; use temp 0.6, top-p 1.0.
- Needs llama.cpp with PR #32704 (loop fix); tagged releases up to b12608 lack it.
- Quants (v3.1): Q4_K_M 17.78 GB, Q5_K_M 20.14, Q6_K 23.64, Q8_0 27.82, IQ3_M 13.26, IQ2_M 11.16.
- **Does abliteration hurt coding/tool calling?** No controlled study found. Evidence is indirect: an arXiv comparison of abliteration tools (2512.13655, 7-14B models, single-author preprint) saw GSM8K change from +1.5 to -18.8 points depending on tool and model; a forum analysis argues refusal/KLD numbers hide damage to tool-call formatting and exact literals in agentic use. Unbound's own evidence shows small drift, but it was never run on a tool-calling benchmark. Verdict: "unmeasured, probably small", but it is the exact area (exact literals, long tool loops) the new use case depends on.

## Candidates

### 1. Ornith-1.5-35B-A3B (DeepReinforce "Ornith")
- ~35B total / ~3B active MoE. Lineage: Ornith-1.0 was built on Qwen3.5/Gemma4 per MindStudio; layer/expert details NOT confirmed (HF card returned 401 to my fetch).
- Vendor-claimed (via MindStudio, Aug 2026): SWE-bench Verified **79.0** (Qwen3.6-35B-A3B 73.4), SWE-bench Pro 59.6, Terminal-Bench 2.1 67.8 (Terminus-2) / 68.5 (Claude Code harness), an MCP tool-use benchmark 70.2 (below Muse-Glimmer-30B 75.5 and Qwen3.5-397B 72.3), Toolathlon-Verified 48.7. Two blogs claim 86; they contradict the other sources, ignored.
- GGUF: bartowski Q4_K_M **21.9 GB** (other builds 20.7-22.4 GB); a guide lists a ~13.7 GB IQ3_XXS-class build with noted quality loss. 21.9 GB means ~16 GB VRAM + RAM with `--cpu-moe`/`-ot`.
- Est. speed: ~25-32 tok/s single stream (like Qwen3.6-35B-A3B, 27-30 measured), prefill probably slower than Inkling. Estimate.
- llama.cpp: bartowski supplies a plain `llama-server -hf` command, so it appears supported. Tool calling with `--jinja` NOT verified; an Ollama listing shows "vision" but not "tools" (unclear meaning). Needs a test.
- License MIT. Not abliterated. Training emphasis on agentic RL (self-improving) suits plan execution; verify on real tasks.

### 2. Qwen3.6-35B-A3B
- 35B / 3B active MoE. Vendor (model card via Unsloth): SWE-bench Verified **73.4**, Terminal-Bench 2.0 **51.5** (Harbor/Terminus-2, 3 h timeout, 5-run mean). A separate paper measured 71.65 on Verified.
- GGUF: Unsloth UD-Q4_K_M/Q4_K_XL ~20-22 GB; 2-bit ~11.8 GiB. Measured here: 27-30 tok/s with `--cpu-moe`.
- llama.cpp: mature. Tool calling works with `--jinja` (qwen3_coder format); use `--reasoning-budget 0` or disable thinking when calling tools, or it burns tokens in the think block. Best-tested tool-call path of all candidates, which matters for long runs.
- License Apache 2.0. Not abliterated. Known quantity; Inkling beats it on vendor numbers and measured speed.

### 3. Qwen3.8-Flash-Next 125B-A6B
- 125B total (one paper says 180B incl. an n-gram embedding table) / 6B active. Vendor: SWE-bench Pro **62.5** (Claude Code harness, temp 1.0, 256K), SWE-bench Multilingual 81.0, DeepSWE 58.7. No Verified number found. Not comparable to Inkling's "Pro v2 Hard 77.9".
- GGUF: Unsloth; a third-party guide says 75 GB at 1-bit up to 355 GB BF16, and the n-gram/PLE layers need >=4-bit. Your IQ2_XS run (15-20 tok/s) is below that floor, which likely costs quality and tool-call precision. A 4-bit build (~70 GB+) does not fit 64 GB RAM + 16 GB comfortably.
- License: Qwen terms (verify). Not abliterated. Not recommended here; slow with parallel slots.

### 4. North Mini Code 1.0 (Cohere)
- 30B / 3B active MoE, Apache 2.0, built for agentic coding. Numbers conflict: Cohere blog 80.2% pass@10 SWE-bench Verified and 55.1% pass@10 Terminal-Bench v2 (pass@10 is not comparable to pass@1); HF eval panel 67.6 Verified, 40.2 Pro, 36 Terminal-Bench 2.
- GGUF: unsloth/North-Mini-Code-1.0-GGUF; Q4 expected ~18-19 GB. Est. 28-35 tok/s. llama.cpp/jinja tool calling not verified in what I read. Below Inkling on the pass@1-style numbers.

### 5. Gemma 4 26B-A4B (Google)
- MoE, 128 experts / 8 active, ~4B active; recommended 16 GB quant IQ4_XS (~14-15 GB, mostly fits VRAM, est. 40+ tok/s). No SWE-bench found (Gemma-4-31B dense: 52 on Verified per Ornith's table). Tool calling in llama.cpp has had template/reasoning-routing bugs (April 2026 fixes, still some user reports); needs `--jinja` with thinking disabled and a recent build; reports say q4 KV cache hurts tool accuracy. Gemma license (not Apache). Weaker and riskier for long tool runs.

### 6. Dense / smaller alternatives (not MoE)
- Devstral Small 2 (24B dense, Mistral): vendor SWE-bench Verified 68.0, Terminal-Bench 2 22.5; ~13 GB at Q4 fits entirely in VRAM; est. 30-40 tok/s single stream, but dense, so parallel slots scale poorly, and weak on Terminal-Bench.
- GLM-4.7-Flash (30B/3B MoE, MIT): vendor 59.2 on Verified; outclassed.
- gpt-oss-120b (117B/5.1B, Apache + usage policy): ~62-63 on Verified, ~65 GB MXFP4; heavy offload, slower, not better.
- Qwen3.8-27B (dense): SWE-bench Verified ~77.8, Terminal-Bench 73.0 (vendor/blog), but Q4 is ~16.6 GB and dense, so it is much slower with offload (est. <12 tok/s) and poor for parallel slots. Strong but wrong shape for this PC.

## Comparison (vendor-claimed unless noted)
| Model | Total/active | Verified | Terminal-Bench | Quant that fits | Est tok/s (single) | License |
|---|---|---|---|---|---|---|
| Inkling 2 Mini (base) | 26B/3.4B | 79.2 | 71.6 (v2.1) | Q4_K_XL ~17 GB | ~37 (measured) | Apache 2.0 |
| Inkling Unbound v3.1 | same | not reported (author: within ~2 pts on HumanEval/GSM8K) | not reported | Q4_K_M 17.78 GB | ~37 (measured) | Apache 2.0 + AUP; abliterated + RL |
| Ornith-1.5-35B-A3B | 35B/3B | 79.0 | 67.8-68.5 (2.1) | Q4_K_M 21.9 GB | 25-32 (est) | MIT |
| Qwen3.6-35B-A3B | 35B/3B | 73.4 | 51.5 (2.0) | UD-Q4 ~21 GB | 27-30 (measured) | Apache 2.0 |
| North Mini Code | 30B/3B | 67.6 (pass@1?) | 36 | Q4 ~18 GB | 28-35 (est) | Apache 2.0 |
| Qwen3.8-Flash-Next | 125B/6B | n/a (Pro 62.5) | n/a | IQ2_XS only | 15-20 (measured) | Qwen terms |

## Recommendation
Ranked for "execute Claude-written plans, 2-4 parallel streams":
1. **Inkling 2 Mini** (base preferred; Unbound only if refusals bite): best vendor agentic numbers, fastest measured, small SWE KV cache, more experts on GPU for parallel slots. Settings: temp 0.6, top-p 1.0, reasoning_effort ~0.6-0.9, llama.cpp with PR #32704.
2. **Ornith-1.5-35B-A3B Q4_K_M**: matching SWE-bench Verified claim, MIT, plain llama.cpp; slower (all-CPU experts) and tool-call template untested. A/B it.
3. **Qwen3.6-35B-A3B**: boring but best-proven tool-calling path in llama.cpp; fallback if Inkling's loops or looped-arch quirks bite in long runs.

Not verified: Ornith's llama.cpp tool-call template, every est. tok/s, parallel-slot scaling (needs a measured `-np 4` run), and every vendor benchmark.

## Sources
- Inkling 2 Mini: https://www.marktechpost.com/2026/11/21/thinking-machines-inkling-2-mini-looped-transformer/ , https://crewmark.ai/blog/inkling-2-mini , https://atomicagent.io/blog/inkling-2-mini/ , https://www.mindstudio.ai/blog/inkling-2-mini-benchmarks
- Unbound: https://github.com/nokeepai/inkling-2-mini-unbound , https://huggingface.co/nokeepai/Inkling-2-Mini-Unbound-GGUF
- Ornith: https://www.mindstudio.ai/blog/ornith-1-5-moe-model-release , https://huggingface.co/bartowski/Ornith-1.5-35B-A3B-GGUF
- Qwen3.6: https://huggingface.co/unsloth/Qwen3.6-35B-A3B-GGUF
- Qwen3.8-Flash-Next: https://huggingface.co/unsloth/Qwen3.8-Flash-Next-GGUF , https://www.datacamp.com/blog/qwen3-8-flash-next
- North Mini Code: https://huggingface.co/CohereLabs/North-Mini-Code-1.0 , https://cohere.com/blog/north-mini-code
- Gemma 4 tool calling: https://insiderllm.com/guides/function-calling-local-llms/
- Abliteration: https://arxiv.org/abs/2512.13655 , https://forum.level1techs.com/t/why-your-local-llm-feels-dumber-than-it-is/253917/11
- Devstral/GLM/gpt-oss: https://www.bodegaone.ai/local-llms , https://vdf.ai/blog/best-local-llm-for-coding/
