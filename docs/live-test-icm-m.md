# Live test: icm-m W and K (540ca00, 3bed56c), 2026-12-12

Own debug instance (a per-thread CARGO_TARGET_DIR), scratch ORCH_HOME, fake CLI only (cli_path checked in settings.json
before the first message), hidden desktop, job object I own (ended only after exe path and creation time matched).
The orchestrator's first turn went through ipcCall over WebView2 CDP in the hidden page. The MCP calls used the
config the fake CLI copied from its own `--mcp-config` argument.

| Check | Evidence | Result |
|---|---|---|
| W overlap | task-1 split into `src/a.rs (parse only)` and `src/a.rs:10-20`. The second `spawn_thread` (w2, role=builder) returned "Warning: w2's file set overlaps other running builders': w1 (task-1-1): src/a.rs." | PASS |
| W read-only | task-2: `src/b.rs (read-only: just parsing)` and `src/b.rs:10-20 (read-only)`. Spawn of r1 and r2: no warning. | PASS |
| K notice | The orchestrator got "thread w1 finished on plan. Check: fail: step 2. Fix before spawning a reviewer.. Its final report: CHECK: fail: step 2" (same for w2, r1, r2). | PASS |
| K log | `.orchestrator/tasks/task-1/log.md`: `task-1-1 check (builder's claim): fail: step 2 (thread w1)` (and 1-2, and task-2's two). | PASS |

Observation (LOW, cosmetic): the notice ends with "." and the post joins `. Its final report`, giving "reviewer.. Its final report".
