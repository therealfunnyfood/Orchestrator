# Agent savings: measured results (task-29, docs/plan-agent-savings.md §3)

Measured with `python -I tools/savings/prefix_stats.py --days 7` over all local Claude Code projects. Cost proxy = input +
1.25 × cache write + 0.1 × cache read + 5 × output. Compare a slice's "after" numbers with the same (model, kind) row.
Sessions started after a release are selected with `--since <release time>`.

## Baseline (frozen 2026-12-12 13:09 local, before any slice ships)

| Model | Kind | n | Prefix median | p90 | First-call cache share | Calls median | Output median | Proxy median | Proxy / week |
|---|---|---|---|---|---|---|---|---|---|
| Opus | review | 24 | 29,162 | 30,866 | 0.66 | 28 | 16,130 | 359k | 9.27M |
| Opus | rereview | 48 | 29,394 | 30,891 | 0.67 | 17.5 | 12,648 | 229k | 12.31M |
| Opus | plan-review | 7 | 30,354 | 30,691 | 0.66 | 19 | 14,141 | 262k | 2.15M |
| Sonnet | review (mostly plan-reviewer role) | 34 | 20,294 | 26,041 | 0.94 | 5 | 3,089 | 61k | 2.51M |
| Haiku | review | 2 | 20,783 | 20,925 | 0.00 | 4 | 3,826 | 73k | 0.15M |
| Opus | orchestrator | 162 | 37,960 | 42,255 | 0.63 | 36 | 18,880 | 595k | 104.17M |
| Opus | thread | 167 | 29,163 | 30,937 | 0.66 | 44 | 30,618 | 675k | 249.23M |
| Sonnet | thread | 164 | 27,856 | 30,013 | 0.67 | 14.5 | 6,825 | 141k | 67.44M |
| Haiku | thread | 33 | 28,023 | 30,192 | 0.66 | 4 | 2,292 | 53k | 2.80M |

Notes:
- The script's classifier is wider than the plan's §1 one-off count (it also counts "Diff-only…" and "You are a fresh
  reviewer" openings), so its review rows differ a little from plan §1. From now on, this table is the baseline.
- Orchestrator sessions (104M/week) cost about 4× all reviews together (~26M). E0/E1 matter more than the plan assumed.
- M0 (hooks and flags): docs/sw-savings-m0.md.

## After each slice

| Slice | Released | Rows compared | Result |
|---|---|---|---|
| A (re-review template) | not yet | Opus rereview | |
| B + S1 + D | not yet | Opus review / rereview, first-call prefix and cache share | |
| C (packets) | not yet | packet-review vs review, same week | |
| E0/E1 | not yet | Opus orchestrator | |
