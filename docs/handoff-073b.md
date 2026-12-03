# Handoff: 0.7.3 slice B (Replace + QR pairing), worktree `..\orch-073b`, branch `api-073b`

Brief: `.orchestrator/tasks/task-2.md` (main tree), subtask B. Design: `docs/api-design.md`
§1.3 step 7, §1.3.1 (QR, lines ~305-605), §8 "QR pairing for phones, and Replace (0.7.3)".
What's built and every mutation run: `docs/api-0.7.3-pairing-notes.md` (§4-§6).

## Done (committed on api-073b, not pushed, not reviewed)

- c838ad4 Q1 Replace. 81107f8 Q3 route + offer state. Next commit: `qr_line` vectors + notes +
  this file.
- `CARGO_TARGET_DIR=%USERPROFILE%\orch-shared-target` (shared with slice A).
- Scratch: `%USERPROFILE%\orch-scratch-073b` (edit scripts, `mut.py` mutation runner and its
  JSON lists). Reuse `mut.py`: `python -I mut.py <list.json>`; each entry is
  `{name, file, old, new, filter}`, old must occur exactly once (mind CRLF in files git
  checked out; files I rewrote are LF).

## Q2, the native QR window: BUILT (see notes §6). Left: steps 6 below (L2 probe), then review

The plan below is kept for the reviewer; steps 1-5 are done.

### Plan as handed off (done)

The API and test seam exist: `open(id, line, expires, on_end) -> Result`, `answered(id)`,
`close(id)`, `manual_code(challenge)`; under `cfg(test)` `open` only records (`test_seam`).
Replace the `#[cfg(not(test))]` fail-closed stub with the real window:

1. Cargo.toml: `qrcode = { version = "=0.15.0", default-features = false, features = ["std"] }`
   (§12.8 already recorded in the notes §5). windows-sys features: add
   `Win32_System_RemoteDesktop` (WTSRegisterSessionNotification) if not present.
2. Pure part (unit-tested): `modules(line) -> (width, Vec<bool>)`: `Bits::new(Version::Normal(v))`,
   `push_byte_data`, `push_terminator(EcLevel::M)`, `QrCode::with_bits`, smallest v in 1..=4;
   assert width 33 for a 50-char line. **Round-trip test**: a small independent decoder in the
   test (format bits from copy 1: (8,0..5),(8,7),(8,8),(7,8),(5..0,8), XOR 0x5412, EC=M,
   mask id; unmask; zigzag read skipping finders+separators+format (9x9 TL, 9x8 TR, 8x9 BL),
   timing row/col 6, alignment 5x5 at 24..28 for v4, dark module; v4-M = 2 blocks x 32 data
   codewords, de-interleave; mode 0100, 8-bit count) gets the line back.
3. Window (`imp`, Windows only), one at a time, own thread + message loop; `open` spawns it and
   waits (≤3 s) on a channel for the affinity result:
   - CreateWindowExW **without WS_VISIBLE**; `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)`;
     `GetWindowDisplayAffinity` must read back 0x11; only then `ShowWindow`. Either fails →
     DestroyWindow, `Err("This PC can't hide the code from screen capture: use paste pairing")`
     (App then drops the offer: already wired in `client_enroll_begin_qr`).
   - `WM_PAINT`: read the affinity back first; not 0x11 → paint blank, call `on_end` (drops the
     offer), stop. Minimised (`IsIconic`) or locked (`WM_WTSSESSION_CHANGE` lock/unlock after
     `WTSRegisterSessionNotification`) → blank + "Restore this window to show the code".
     Answered → "A device answered this code. Your phone should now show a fingerprint. If it
     doesn't, Cancel." for good. Else the QR (FillRect per dark module, 4-module quiet zone)
     or, after **Show the code as text**, `manual_code(challenge)` with "Pairing code: type this
     on your phone".
   - `WM_PRINT`/`WM_PRINTCLIENT` → fill blank, return 0. `WM_SETTEXT` from other processes
     ignored (copy native_allow's `text_proc` approach; window text = title only).
   - Buttons: Cancel and Show the code as text (plain BUTTONs: they can't enrol). Cancel, close,
     and the expiry timer (at `expires`) → `on_end()` + DestroyWindow. `answered(id)`/`close(id)`
     post WM_APP+n to the window if its id matches; close zeroes the line (`zeroize`-style
     overwrite of the String's bytes) and destroys.
   - Never SetForegroundWindow tricks beyond a normal show; never touch other windows.
4. main.rs: nothing more (begin/confirm/exit wired). Check `pairing_shutdown` closes it at exit.
5. Window tests, **hidden desktop only**, `#[ignore]` + `ORCH_UI_TESTS=hidden` exactly like
   `native_allow/tests.rs` (copy `HiddenDesktop`, `require_opt_in`; add a `test_may_open`
   guard to `imp` that panics when the thread is on the input desktop): created hidden and
   shown only after read-back (hook `on_shown` in test builds); a forced affinity failure never
   shows a code; a paint with the affinity cleared (`SetWindowDisplayAffinity(WDA_NONE)` from
   the test, same process) paints blank and calls `on_end`; `WM_PRINT`/`WM_PRINTCLIENT` blank
   (PrintWindow into a DC, all pixels white); minimised and a simulated lock paint no code;
   `answered` stops the code; `close` destroys; `WM_GETTEXT` returns only the title. Detect
   "painted a code" by a test-only paint counter/state, plus PrintWindow pixel checks.
   Run: `ORCH_UI_TESTS=hidden cargo test native_qr -- --ignored`. Mutation-run each guard.
6. L2 capture probe list (§1.3.1) into `docs/qa/` once on this PC (hidden desktop): PrintWindow
   0 / PW_CLIENTONLY / PW_RENDERFULLCONTENT, BitBlt screen DC and window DC, WGC, DXGI dup,
   Magnification. A path that sees the code is a finding, not a blocker.
7. UI already sends `{op: "client_enroll_begin", qr: true}` and handles `step: "qr"`.

## Merge notes for slice A (settings/spend)

- `clients_app.rs`: A changes the `x == "decide"` line in `client_enroll_confirm` (kept as is
  here) and the one in `client_enroll_ask` (**rewritten here**: the ask now lists every scope
  per workspace, so settings/spend show automatically; resolve by keeping this version and
  applying A's decide|settings|spend rule only to the confirm line).
- `clients.rs`: no edits near `SCOPES`. `api/mod.rs`: one added test module line.
- `docs/api-vectors.json`: only a new `qr_line` key (regenerate after merge with
  `ORCH_WRITE_VECTORS=1 cargo test api_vectors` if both sides changed it).

## Then

Fresh Opus-high review of c838ad4, 81107f8 and the vectors commit (review log
`docs/review-log-api.md`), the red team in §8 "Red team", the orchestrator-api.md owner gets
notes §1. C: free at handoff: 96 GB.
