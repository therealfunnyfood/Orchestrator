# Review: pipeline wave 4 plan (docs/pipeline-wave4-plan.md @ dbbdebc)

Fresh Opus 5.5 plan review, 2026-12-05. Verdict: **FIX-REQUIRED** (1 HIGH, 6 MED, 7 LOW). Plan not edited.

What holds: almost every anchor matches main (pipeline.rs 36/37/42/83/133/156/181/190/213/225/537, pipeline_decide.rs
160/299/326/332/343/359/367/384-386, pipeline_app.rs 81-148/188/199/225-243, digest_app.rs 73/86, main.rs 126/787-791,
routes.rs 308-329 and the WindowAlways list at ~401, mcp.rs 271/1714/1835-1864, app.js 4395/4475/4516/4658/2542,
pipe_items.js 68, app.css 886, web.rs 32-33/108/453). The only bad anchor is `pipeline_timing` (LOW-11). At most 3
slices run at once; every slice has a test stub from S0; new ops are sealed, not routes, not USER_OPS, not MCP tools;
the opener is stubbed under cfg(test) and checked statically; P20 runs nothing; ids are `[a-z0-9-]` so
`reports/<pid>/<item>.md` can't traverse. Every security test has a mutation list. Opus HIGH on S0-S3 is justified
(seal, approval gate, file-system input, desktop opener); S4/S5 at medium is right. No model over-use.

## HIGH

1. **Slice 3 P28 (opener)**: "absolute path as its single argument (always starts with a drive letter, so it
   can't be read as a switch)" is wrong twice. (a) `canonicalize` on Windows returns `\\?\C:\...`, which
   explorer.exe doesn't take as a folder (opens a default location). (b) explorer.exe splits its command line on
   commas (`/root,`, `/select,`, `/e,`), and `check_path` allows `,` in `output_dir`; an agent can create a folder
   named e.g. `out,/select,<other>` inside the workspace, pass every check, and the user's click makes Explorer
   act on another target (a file target is opened via its association). Fix: strip `\\?\` (refuse `\\?\UNC\`),
   refuse any path containing `,` `;` `"` or a component starting with `/`; tests for each; mutation: drop the
   comma refusal → red.

## MED

2. **S1/S2 file collision**: P20 changes what `gate: check` means, so `docs/content-pipeline-protocol.md` (line 56:
   "`check` (an automatic check)") and the `check` field text in `mcp.rs` `pipeline_tools` (280) must change, but
   both files are owned by S2. Fix: S0 writes both texts (P3 and P20 wording are known now), or S1 owns them and S2's
   text goes in S0.
3. **S1 ownership of pipeline_app.rs is too narrow** ("decide_checked gate line only"): S1 also has to change
   decide_checked's fingerprint (check cells bind to outputs + evidence + result), `pipeline_decide`'s Approve
   (note "override"), and the scan's tldr text (pipeline_app.rs:120). Also `Checked.out.hashes` feeds takes
   (pipeline_takes.rs:116, "fewer hashes than outputs: nothing"): say evidence hashes go after outputs (or are not in
   `hashes`) so Redo's take copy stays aligned. Fix: list these lines as S1's; add a takes test for a check-cell Redo.
4. **P20 migration not addressed (missing Q9)**: today a `check` stage is ignored by `cells`/`blocked_by`/
   `pipeline_finished`. After S1 every existing check stage whose agent never wrote `check` (the protocol never
   required it) or wrote warn/fail becomes "awaiting": downstream stages blocked, finished/archived items silently
   un-finish (status.rs archived filter), and the first scan raises one Needs-you entry + phone push per old cell.
   Fail-closed is right, but say so: changelog + protocol line, a test with a pre-S1 manifest (done check stage, no
   `check`) asserting the new state, and batch the first-scan notify (one summary push per pipeline, not per cell).
5. **Q6 / round A ordering**: S3 runs in parallel with S2 but calls S0's `checked_dir` stub (Err), so S3's own
   security tests (stub records the exact dir; junction/`..`/missing/file/app-data refused) can't go green or be
   mutation-checked until S2 merges. Fix: S0 implements `checked_dir` with its tests (Opus HIGH, reviewed once);
   S2 and S3 only call it. Otherwise move S3 to round B.
6. **P3 young file + mtime cache = file never taken**: a file < 10 s old is skipped, and "a dir whose modified time
   is unchanged since the last listing is not re-read"; NTFS dir mtime doesn't change when a file's content is
   written, so the skipped file is never picked up until something else changes the dir. Fix: don't cache a listing
   that skipped a young/temp file (or cache mtime + a "pending" flag); test: young file then wait → taken with the
   dir untouched; mutation: cache regardless → red.
7. **P3 hot-path bound + reuse**: worst case per scan is 100 dirs x 500 entries, each needing a plain-file check
   (nlink needs a handle open on Windows) on the blocking scan, which also runs after every agent `pipeline_update`
   (mcp.rs:1206), possibly concurrently with the 30 s tick. Fix: a per-workspace per-scan budget of file checks
   (e.g. 1000), only check names not already in outputs, reuse the preview's plain-file check
   (pipeline_preview.rs open_plain/`Checked`) instead of new nlink code (dup would be a MED), and put the cursor/
   cache behind one lock.

## LOW

8. S0 `pipeline_trail_decision(c, d: &Decision)` "after the broadcast": decide_record moves `d` into the store
   (pipeline_app.rs:228); S0 must take `&d` before the insert or clone.
9. Windows device names pass `check_id` (`con`, `nul`, `aux`, `prn`, `com1`-`9`, `lpt1`-`9`): refuse them as path
   components in P29 save and `checked_dir` (`{item}` = `con`).
10. P29 escaping: also fold newlines/control characters to spaces (a newline + indent or `===` makes code/headings)
    and escape `|` anywhere if the report uses tables, plus `!`, `(`, `)`.
11. `pipeline_timing` is a store field of per-stage run aggregates (pipeline_eta.rs:76), not a per-item timing
    function: say per-item work time comes from the item's `started`/`finished` (parsed RFC 3339 only).
12. P3 vs agent replace: `pipeline_update` outputs "replaces the list", so the agent drops app-added files and the
    watch may re-add them (after a restart or a dir change). Define it (e.g. a per-cell set of paths the agent
    removed is never re-added) and test it.
13. P23 trail files for pipelines no longer listed are never pruned; prune with `pipeline_stall_prune`'s `good` list.
14. Flagged `/api/open` is worse than stated: with `how=editor` it runs `cmd /c code -g <path>` (web.rs:467), a
    cmd command line built from a client path (`&`, `|` in a path). Raise its priority.

## Open questions

Defaults Q1-Q5, Q7, Q8 are fine. Q6: disagree (finding 5). Missing Q9: migration of existing check stages
(finding 4). Design-doc changes (P23 from the app's record not the manifest; P22 no send box; P26 "approved since"
instead of "finished") are fine; record them in content-pipeline-design.md when merged.
