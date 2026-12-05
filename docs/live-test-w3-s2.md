# Wave 3 Slice 2 (P12 compare with the previous take): evidence (2026-12-05)

Build: branch `w3-s2`, debug build. Spec: docs/pipeline-wave3-plan.md "Slice 2: previews".

## Live run (own instance only)

`target\debug\orchestrator.exe` on a separate hidden desktop (`CreateDesktopW` + `STARTUPINFO.lpDesktop`),
scratch `ORCH_HOME` with `cli_path` = a fake CLI (checked before any message), driven over WebView2 remote
debugging (`Runtime.evaluate` in the hidden page). One scratch workspace; pipeline `p`, item `i`, stage `a`
(gate user) listing `out/a.png` (32x32 red), `out/a.mp3`, `out/a.txt` (3 lines).

| # | Check | Result |
|---|---|---|
| 1 | Redo over the window IPC (`pipeline_decide`, fingerprint from the board) | PASS: `state: redo`; `extras.takes["i/a"]` = paths `[out/a.png, out/a.txt]`, `not_kept: [out/a.mp3]`; takes folder holds `0.png`, `1.txt`, `take.json` |
| 2 | Rewrite PNG (blue) and TXT (one line changed, one added) on disk, open the board, click "Compare with previous take" | PASS: two images loaded (`/take` and `/file`), pixel (1,1) = red previous / blue now; text diff `  line one`, `- line two`, `+ line TWO changed`, `  line three`, `+ line four added`; "Not kept (audio and video aren't): out/a.mp3" |
| 3 | Edit `1.txt` in the takes folder on disk | PASS: `GET …/take?path=out/a.txt` → 404 `no such file`; the compare view shows "Can't show the previous take…"; the untouched PNG still serves 200 |

The instance ran the fake CLI only (one line in its `fake-calls.log`); no real `claude.exe` was its child.
Stopped by PID tree; scratch home, workspace and scripts deleted.

## Mutations (each restored from a saved copy; `cargo test -q pipeline_takes`)

All RED: drop the per-file SHA-256 check on copy; compare the copies with the stage fingerprint (mixed-stage
test); eviction inside `pipeline_take` (1 GB test); drop the per-serve SHA-256 recheck; serve by client path;
drop `within` (`open_inside` unit test); folder key without `ws_key`; copy without `open_plain` (plain
`File::open`); hash taken from the copy instead of the source handle (brief LOW a: copy = source bytes; not
rereview2 LOW-1); `take.json` without whose take it is (LOW b); tidy ignoring the one-minute freshness
(LOW c); `pipeline_take` moved after the note is sent (redo-order test).

review-w3-s2 fixes (tests seen red before each fix, then each guard mutated, all RED): `Take::is_for`'s
folder-name check → `!name.is_empty()` (leftover `.old-`/`.tmp-` folder test and another-cell's-take.json
test); no freshness recheck before eviction (rewritten-after-scan test); keeping the older take when a redo
keeps none (two-redos-old test); rereview2 LOW-1, now built: each copy must also match decide_checked's
`c.out.hashes[i]` for that output (the redo call passes outputs zipped with those hashes); dropping that check
turns the changed-between-check-and-copy test red.

## Not done / notes

- The tests were written with the code, not run red against the S0 stubs first; each guard's mutation was run instead.
- Both test files use the shared `crate::local_setup::tests::junction` (the duplicate helpers were removed).
- `pipeline_preview.rs`: `kind_of`, `key`, `headers` made `pub(crate)` (one word each; Slice 3 owns the file).
- `vault.rs`: one cut-scan allowlist line for the takes folder name (a hex prefix of a hash).
