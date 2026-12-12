# Brain Part A evidence (branch brain-a, base cf197de = v0.8.3)

Commands (CARGO_TARGET_DIR=orch-shared-target): `cargo build -q` ok (dead-code warnings only: nothing calls brain.rs until Parts B/C);
`cargo test -q` = 1246 passed, 0 failed, 29 ignored (pre-existing ignores). `cargo test brain_` = 19 brain tests listed by name, all ok:
brain_frontmatter_round_trip, brain_slug_rules, brain_write_read_and_central, brain_write_refuses_broken_links_and_long_bodies,
brain_search_title_beats_body, brain_search_rebuilds_after_external_edit, brain_index_regenerated_on_write, brain_set_pinned_and_over_budget,
brain_set_commit_on_and_off, brain_set_commit_refuses_custom_content, brain_set_commit_refuses_links, brain_obsidian_uri_encodes,
brain_obsidian_uri_refuses_outside_paths, brain_guard_refuses_dot_dot, brain_guard_refuses_streams_reserved_and_absolute,
brain_guard_refuses_junctions, brain_write_refuses_secret_in_body_title_and_pem, brain_write_refuses_saved_vault_value, brain_secret_shapes_are_refused.
Existing tasks tests untouched and green.

## Mutation checks (guard removed -> named test red -> restored -> green)
| id | mutation | red tests |
|---|---|---|
| M-A1 | `confined_under` component loop accepts `..` | brain_guard_refuses_dot_dot, brain_obsidian_uri_refuses_outside_paths |
| M-A2 | `guard` without `no_links_under` | brain_guard_refuses_junctions |
| M-A3 colon | drop `':'` (ADS) check | brain_guard_refuses_streams_reserved_and_absolute |
| M-A3 reserved | drop reserved-name check | same test |
| M-A3 abs/UNC | drop BOTH the early absolute check and the Prefix/RootDir loop refusal in `confined_under` | same test (each alone stays green: two layers by design, and `no_links_under`'s strip_prefix is a third) |
| M-A4 | drop `secret_like` call in `write` | brain_write_refuses_secret_in_body_title_and_pem, brain_write_refuses_saved_vault_value |
| M-A5 | drop generic-shape half of `secret_like` | brain_secret_shapes_are_refused, brain_write_refuses_secret_in_body_title_and_pem (vault test stays green) |
| M-A6 | `set_commit` overwrites unknown content | brain_set_commit_refuses_custom_content |

## Deviations from the plan
- `Brain` has an extra `base` field (the folder holding the vault) so link checks cover `.orchestrator/` itself.
- Index stamp is (count, newest mtime, total bytes), not just count+mtime.
- `pinned_core` leaves out a pinned note that doesn't fit (whole notes only) and sets `over`.
- Free-text cuts in brain.rs avoid slicing/take so `vault::cut_scan_tests` stays green without touching vault.rs.
- Secret fixtures are concatenated at runtime; no literal tokens in the repo.
