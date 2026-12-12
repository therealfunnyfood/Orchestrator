# Review log: flaky tests

- 2026-12-01 | flaky-bookkeeping | 339f190+05c0442 | PASS-WITH-NITS | 05c0442 is the cherry-pick of the reviewed 339f190 onto release-next; same patch-id (ec65baf4e44b), no changes. Review below.
- 2026-12-05 | review-rel-078 | 89fc61f | PASS | flaky fix reviewed in release review (docs/review-log-release.md, review-rel-078): cloud::SERIAL is #[cfg(test)], held by both BUSY tests; nothing weakened or ignored; mutation (drop stop.send in local_eval.rs run_one) fails the stuck-run test (stops 0 != 1).

## 339f190: re-drain the unknown-id bucket in `a_revoked_id_is_no_way_around_the_unknown_id_bucket`

Reviewer: Claude Opus 5.5 (fresh, diff-only). Verdict: **PASS-WITH-NITS**.

What the diff does: adds `redrain`, which sends revoked-id + wrong-key requests until one carries
`Retry-After`, and calls it before each of the four Retry-After checks.

Checks:
- Bounded: at most 30 requests (burst is 10, `UNKNOWN_LIMIT` auth.rs:211), then it panics with a clear message. It can't hang.
- Doesn't mask the property: `redrain` uses a bad signature, so it goes through `refuse_sig` (auth.rs:311),
  not the revoked-after-signature path in `after_sig` (auth.rs:320). The final check (valid revoked request
  must carry Retry-After) still depends only on auth.rs:320 taking from the bucket. If revoked bad-signature
  requests stopped drawing, `redrain` would panic and the initial `limited > 0` assert would fail, so that path is
  still covered too.
- Not weakened: every original assert is unchanged. The live 200 at the end now runs against a bucket that is
  definitely empty, which makes it a stronger check.

Evidence:
- Mutation: auth.rs:320 `self.take("?", …).err().and_then(…)` replaced with `{ let _ = (class, now); None }` →
  test FAILED at v1b2_probe_tests.rs:206 "a valid revoked request didn't draw from the bucket". File restored
  from a byte copy; `cmp` was identical and `git status` was clean.
- `cargo test -q`: 407 passed, 0 failed, 8 ignored. Target test run 10× in a row: 10/10 pass.

Nits (LOW):
- v1b2_probe_tests.rs:173: `redrain` hardcodes `"/api/v1/me"` when it could take `me`. This is cosmetic.
- There's still a small race: a refill between `redrain` returning and the check request (it needs a stall of about 0.5 s
  between two back-to-back requests). The window is now one request instead of the whole sequence, which is acceptable.
  An injected clock in `Guard` would remove it completely, but that's out of scope for a test-only fix.

- 2026-12-12 | review-plan-flaky | plan-flaky-tests.md (uncommitted) | FIX-REQUIRED | causes A-C confirmed at the cited lines; HIGH: step 3 fixes A.1 by widening timeout 4 s -> 15 s (still a race, rule: no longer timeouts as the fix); a deterministic option exists: spawn the `hang` fake in a test job, wait for the atomic `pids`, then call `drive` (imagegen.rs:530) with a short timeout. MED: step 2 `same_alive` near-duplicates `local_gpu::holder_alive` (:84) and Ours; pin with `Ours` while the fake runs instead. LOW: step 5 `Instant::now().checked_sub(601 s)` panics on a box up < 10 min; 4b `!alive()` with no wait leans on killfix `wait_empty(5 s)` whose result is ignored; no fallback named if killfix stays FIX-REQUIRED. Rest OK: steps 1, 4a/4b, 5 remove the races; mutations, fault injections, merge order, ETA present; kill-safety and test-only scope hold.

- 2026-12-12 | rereview-plan-flaky | plan-flaky-tests.md rev 2 (uncommitted) | FIX-REQUIRED | rev 1 findings fixed: 3a is deterministic (spawn_in_job into a test Job, wait for atomic pids, then `drive` with 500 ms; signatures match killfix:imagegen.rs:527, runner.rs spawn_in_job, Ours::open(pid, exe, SystemTime) is pub(crate) in pub(crate) mod tests); no dup helpers (Ours on killfix path, holder_alive local_gpu.rs:84 only on fallback); step 5 skew is #[cfg(test)], forward-only, release path equals `elapsed()`, M6/M7/M10 trip as traced: acceptable; 4b samples alive() at lock time; fallback table sound. MED §Plan 4a: the kept 60 s "the fake never started" bound (killfix:imagegen_tests.rs:415) still counts GEN_LOCK queue time, the same B.2 cause the plan estimates at 20-100 s under load; drop that cap and let the call's own QUEUE_WAIT/finish bound it, or wait on pids with no queue-time cap. LOW §Real gap/§ETA/§Merge order: the Cleanup wait-until-empty fix is now killfix rev 15; remove it from this slice and its ETA row, and make step 1 of merge order "killfix incl. rev 15" (4b relies on it). LOW §Mutations M4: may not trip without the injected pause; keep the honest report. Nit 3a: with 500 ms the message reads "didn't finish in 0 s"; assert "didn't finish" only, as written. Kill safety, no #[ignore], no longer timeouts, mutation table: OK.
- 2026-12-12 | rereview2-plan-flaky | plan-flaky-tests.md rev 3 (uncommitted) | PASS-WITH-NITS | diff-only re-check of 77da5cf: MED 4a fixed: exec.log is written only by the fake's exec path (killfix:imagegen_tests.rs:97), never by `login` (exits at :84-93), and exec spawns only after GEN_LOCK (killfix:imagegen.rs:304) and login_check (:305); codex-home is per test root, so no other test writes it. QUEUE_WAIT (600 s, :34) is the right queue bound, and its "another image is still being generated" error ends the call so the `&mut call` arm panics with it. LOWs fixed: Cleanup row/ETA row gone (dependency stated at plan :140-141), merge order step 1 says "including rev 15", 3a asserts "didn't finish" only. Nit: exec.log appears after the fake has started and read stdin, so the 60 s bound begins a little after the lock is taken, not at it; harmless (start-up before it is bounded by job.timeout), only the wording "once the lock is held" is loose.
