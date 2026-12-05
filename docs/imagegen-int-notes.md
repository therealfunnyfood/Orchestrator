# imagegen-int merge notes

Base main 8ffae61. Merges (--no-ff), in order: local-ctx (f763e94), imagegen-s3 (7e663fd), imagegen-s2 (2151707).
imagegen-s1 has nothing that is not already in imagegen-s3 (`git log imagegen-s3..imagegen-s1` is empty).
imagegen-s2's LOW-fix commit 2151707 is included but not yet re-reviewed.

## Conflicts

### Merge 1: local-ctx
- `docs/review-log-providers.md`: both sides added rows at the end of the table. Kept every row from both.
- `CHANGELOG.md`: both sides added a bullet in the same spot (main: Settings keeps your place; local-ctx: keys move to the vault). Kept both.

### Merge 2: imagegen-s3
- `src/app.rs` `USER_ONLY_SETTINGS`: HEAD (local-ctx) added `local_context`, s3 added `image_gen`, `image_gen_daily_cap`, `image_gen_any_provider`. Union: array length 23, s3's doc line kept.
- `CHANGELOG.md`: both sides added a bullet at the top (task-tools warnings; Google image generation). Kept both.
- `docs/review-log-providers.md`: kept all rows of both; s3's rows placed right after the existing table rows.

### Merge 3: imagegen-s2
- `src/app.rs` settings JSON: HEAD had `image_gen_any_provider`, s2 added `image_gen_cap_max`. Kept both keys.
- `docs/review-log-providers.md`: s2's review row added after the existing table rows; nothing dropped.

Not built when this was written; see the final report for build and test results.

## Review fixes

bb4ddb9: MED-A agy counter uses imagegen::usage_file()/today(); MED-B Settings provider select (off/chatgpt/google) + image_gen_any_provider toggle, status reports provider; LOW-1 status route returns 500 on a failed task; LOW-2 refusal tests cover google and image_gen_any_provider. Not built or tested yet.
