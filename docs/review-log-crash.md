# Review log: crash fix

## 3f27ce5 + c62965f (fix-crash vs main): PASS-WITH-NITS, 0 HIGH, 0 MED, 7 LOW

Commits covered: 3f27ce5, c62965f
Reviewer: Opus 5.5 (fresh, not the builder). 2026-12-02.

### Evidence
- `cargo test -q` (full suite, builder's target dir): 609 passed, 0 failed, 11 ignored.
- Mutation 1 (c62965f): `if !job.assign(h)` changed to `if false && !job.assign(h)` in src/runner.rs.
  agent_processes_end_when_the_app_crashes FAILED ("the agent process outlived the crashed app"); the test then
  killed its own sleeper by pid. Restored with checkout; `git diff --quiet` clean.
- Mutation 2 (3f27ce5): removed `rt().enter()` in handle_ipc AND ran local_setup_start inline again.
  set_up_for_me_from_the_window_thread... FAILED; panic at src/app.rs:999 (`tokio::spawn` in App::enqueue), which
  reproduces the diagnosis. Restored; clean.
- Mutation 3: removed only `rt().enter()`: the test still passes (see LOW 5).
- After the runs: no process from this worktree's target was left running (checked by executable path).

### 3f27ce5: diagnosis and fix
Diagnosis is plausible and reproduced: the window thread has no runtime, App::enqueue calls `tokio::spawn`, the
panic reaches the WebView2 COM callback (an extern "system" frame that can't unwind) and Rust aborts with
fast-fail 0xc0000409. The fix removes the path at its root (handle_ipc enters the app runtime, so every op can reach
`tokio::spawn`) and adds a catch_unwind boundary for any other panic in an op. Entering the handle does not mark
the thread as "inside a runtime", so the `rt().block_on` calls elsewhere are unaffected. No panic=abort in
Cargo.toml profiles. Ops now on `rt().spawn` run in tasks, where a panic stays in the task.
Other callbacks checked: the tray, menu and hotkey handlers only send events or use `rt().spawn`; the plain OS
threads in handle_ipc (copy, native Allow dialog) don't reach `tokio::spawn` as far as I traced.

### c62965f: job object
- Lifetime: `app_job` keeps the Job in a `static OnceLock`; statics are never dropped, and `get_or_init` blocks
  concurrent callers, so only one job is created and its handle is never closed early. On a failed Job::new the
  partially built job is dropped (handle closed) and None is cached; turns run as before.
- Error paths: a failed assign logs and resumes (the turn runs without the guarantee). A failed resume kills the
  child and returns Err; tokio reaps the dropped child. CREATE_SUSPENDED is ORed with CREATE_NO_WINDOW, the
  same flag build_command sets, so no flag is lost. `#[cfg(not(windows))]` is a plain spawn.
- Nested jobs: the local model server's job is created and filled by the app process, not by a CLI, so it isn't
  nested in this job. Nested jobs work on Windows 8 and later anyway (for example a test instance started by an
  agent).
- Restart/update: nothing re-attaches to running turns (no persisted CLI pids). Graceful quit already ran
  stop_all + kill_tree. The self-updater's installer is spawned by the app process itself (src/updates.rs:76),
  not by a CLI, so it is not in the job and survives the app's exit. Nothing in the repo uses
  CREATE_BREAKAWAY_FROM_JOB. Verdict: "turns end when the app restarts" breaks no existing in-repo behaviour; see
  LOW 3 and 4 for the user-visible edge cases.

### Findings
1. LOW src/runner.rs:287: `else { return Ok(child) }` returns a child that is still suspended, which would hang
   the turn. In practice this can't happen (a freshly spawned tokio child always has a handle and id), but it
   should resume or kill and return an error, not return Ok.
2. LOW src/main.rs:988 and src/main.rs:1003: `.expect("window")` and `.expect("webview ...")` in `make` also run
   from the event loop for PopOut/PopPane. A WebView2 failure on a pop-out panics in the tao loop and ends the
   app (exit with a panic, not fast-fail). This is the highest-ranked sibling crash risk; a toast would be better.
3. LOW src/local_supervisor.rs:184: the job has no BREAKAWAY_OK. A program an agent runs that asks for
   CREATE_BREAKAWAY_FROM_JOB now fails to start (access denied). This is needed for the guarantee and nothing
   in the repo uses it; worth a line in the docs.
4. LOW (behaviour): processes an agent deliberately left running after its turn (a detached dev server, a
   Start-Process'd tool, a scratch test instance whose parent shell exited) used to survive quitting the app,
   because kill_tree follows only live parent links. Now they end on quit, restart, update or crash. This is the
   intended change; mention it in the changelog.
5. LOW src/app/local_setup_app.rs:300: the regression test fails only when both guards are removed. Removing
   `rt().enter()` alone still passes, so the general guard has no test of its own. A test that sends an op still
   handled inline that reaches `tokio::spawn` would cover it.
6. LOW src/main.rs:286 and src/app.rs:992-999: a panic that is caught can leave state half-done. For example
   enqueue marks the worker started before `tokio::spawn`, so a panic there would stall that queue until
   restart. Nothing reaches it now; noted for the catch_unwind boundary.
7. LOW src/main.rs:280-286: handle_ipc's doc comment ("Messages the desktop window's page sends...") now sits
   above ipc_entry and runs into its doc text; handle_ipc at :300 has no doc comment.

Generic/open-source: no user- or PC-specific names, paths or comments in either commit.

## c2a2eb3 (diff-only re-review of fixes since fd7f5aa): PASS, 0 HIGH, 0 MED, 0 LOW

Commits covered: c2a2eb3
Reviewer: Opus 5.5 (same reviewer as fd7f5aa, diff-only). 2026-12-02.

### Evidence
- `cargo test -q` full suite: 611 passed, 0 failed, 11 ignored.
- Mutation A: removed `rt().enter()` in handle_ipc: a_window_op_that_spawns_inline_runs_in_the_app_runtime FAILED
  (panic at the inline tokio::spawn). Restored.
- Mutation B: agent job without BREAKAWAY_OK: only_the_agent_job_allows_asked_for_breakaway FAILED. Restored.
- Mutation C: agent job with SILENT_BREAKAWAY_OK instead: same test FAILED. Restored.
- Mutation D: the local server's Job::new also given BREAKAWAY_OK: same test FAILED (line 165). Restored.
- `git diff --quiet` clean after all runs.
- `cargo build --release`: the string "test_spawn_inline" appears 0 times in target/release/orchestrator.exe
  ("local_setup_start" appears once, so the check works). The hook sits under `#[cfg(test)]` at src/main.rs:327.

### Verified claims
- Pop-out and pane creation failures: `make` returns Result; PopOut/PopPane call window_failed (log + toast)
  and skip. The main window still `.expect`s at startup, before the event loop runs, so it is not a COM callback.
- runner.rs:287-292: with no handle or pid the child is killed and Err is returned, never a suspended Ok.
- Agent job = KILL_ON_JOB_CLOSE | BREAKAWAY_OK (not SILENT). Local server job (Job::new) = KILL_ON_JOB_CLOSE only.
- handle_ipc's doc comment is back above handle_ipc. Changelog 0.7.2-7 states the behaviour change plainly.

### Deferred item (queue left stalled after a caught panic in enqueue, fd7f5aa LOW 6)
OK as a post-release follow-up. No current op panics between "worker marked started" and `tokio::spawn`: the
runtime guard closes the only known cause. The effect is limited to one queue until restart, not a crash.
