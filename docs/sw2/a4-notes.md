# SW2 A4 slice notes: event scope, Guest profile, guest event allowlist

Plan: `docs/plan-shared-workspaces-v2.md` §4 A4. Base: main a7aae55 (A1, K1-K4, A3, B1, B2 merged).

## Post-K ranges (at a7aae55, before editing)

- `src/events.rs`: `Hub` struct 16-47 (private `tx` at 21); `subscribe()` 106-108; `receiver_count`
  / `inject_raw_for_test` 110-119 (test, kept); `emit` 173-212 (bus send 208); `turn_end` 234-244
  (flush via `send` 240); `broadcast` 249-254; `send` 257-259 (the one redacted send);
  stream sink `translate` 342-372 (delta via `send` 364).
- `src/web.rs`: `/ws` pump subscribe 255; legacy business feed subscribe 670.
- `src/api/v1_events.rs`: `visible` 36-110; `events` 219-300 (subscribe 232); tests 344, 386, 415, 443, 466.
- `src/scrub.rs`: 1-517 (K's `SecretSet`/`Secrets`/`StreamScrub`/`GapTrack`; test mods 509-517).
  A4 adds no code to it apart from the `guest` submodule declaration.
- `src/app/needs_app.rs`: per-entry announce 963. `src/store.rs`: `Store` skip fields 405-417, `save` 466.
  `src/app.rs`: `Hub::with_secrets` 579.
- K's subscribe sites: 47 in total, not the plan's 31 (later merges added test sites).
  3 are production (`web.rs:255, 670`, `api/v1_events.rs:232`) and 44 are test lines (legacy_tests 1,
  pairing_tests 3, v073_settings_tests 2, v1b2_tests 2, v1_events 5, v1_tests 3, clients_app 1,
  needs_app/tests 6, app.rs 2, mcp.rs 2, preview/mod.rs 1, scrub/sink_tests 12, scrub/tests 1,
  share/ops_tests 1, vault.rs 2). All are renamed to `subscribe_all()`, the rename only.

## Design decisions (orchestrator-approved 12-12)

1. The window bus stays `Receiver<String>`, so `subscribe_all` is a pure rename. A second private
   channel carries `HubEvent { ws, line }` for `subscribe_ws`; both are fed by `Hub::put`, the one send.
2. The stamp comes from `workspaces::Scopes` (key → WorkspaceId), rebuilt only in `Store::save`, so
   `emit` never takes the store lock (some of its ~150 callers hold it). Missing or stale keys are
   unstamped, so they are dropped (fail closed). Audit of places that add a workspace without a save:
   thread creation (`app.rs` `create_thread_as`, push + save), `create_workspace` (`command_app.rs`,
   entry + save) and `App::new` (entries, then save before the hub is built) all save under the same
   lock. A workspace whose id `notes_mut` mints without a save stays unstamped until the next save.
3. `Need` has no `audience` field until V1. The announce sends a fixed `"audience": "host"`.
4. No production caller exists before V2, so the scoped bus, `Scopes`, `guest_events` and
   `scrub::guest` carry `#[cfg(test)] // V2 removes this cfg(test)` (A1's pattern; no `#[allow]`).
   The commit body lists every site.

## Wiring audit

| New item | Called by (file:line) | Proving test |
|---|---|---|
| `Hub::put` (stamp + scoped send) | `events.rs:309` (`emit`), `:360` (`send` ← `broadcast`, `turn_end` flush, `translate` deltas) | `emit_stamps_ws` |
| `Hub::stamp` | `events.rs:204` (`put`) | `emit_stamps_ws`, `unstamped_event_never_reaches_peer` |
| `Store::refresh_scopes` / `Scopes::rebuild` | `store.rs:472` (`save`) | `missing_or_stale_key_is_unstamped` |
| `Hub::scoped_by` | `app.rs:582` (`App::new`) | every App-based scope test (`emit_stamps_ws`) |
| `Hub::subscribe_all` | `web.rs:255, 670`, `api/v1_events.rs:232` | existing ws/v1 feed tests; `window_ws_output_unchanged_by_the_scope_stamp` |
| `Hub::subscribe_ws` / `WsReceiver` | tests only (V2: the guest events row) | `unstamped_event_never_reaches_peer` (recv skips unstamped) |
| `guest_events::filter` | tests only (V2's subscription) | `guest_event_fields_allowlisted`, `client_enrolled_never_reaches_guest`, `every_event_kind_classified`, `needs_announce_event_host_only_filtered` |
| `Secrets::text(Profile)`, `guest_value`, `GuestHold` | tests only (V2 gateway step 8) | `guest_profile_patterns` + 4 ported vector tests |
| announce `audience` | `needs_app.rs:965` | `needs_announce_event_host_only_filtered` |
| Peer egress sites | `guard_tests.rs` `send_sites` (`remote/`) | `sse_and_ws_sites_exact`, `send_site_scan_sees_new_and_changed_sites` |

## Mutations (each was RED, then reverted)

M1 an unstamped event matches any scope → `unstamped_event_never_reaches_peer`. M2 an unlisted kind is
allowed by default → `every_event_kind_classified`. M3 `v1:client_enrolled` added to the list →
`client_enrolled_never_reaches_guest`. M4 the Needs audience check dropped → `needs_announce_event_host_only_filtered`.
M5 whole events passed → `guest_event_fields_allowlisted`. M6a/b/c a prefix (`glsa_`), a keyword (`passwd`)
or the path layer dropped → `guest_profile_patterns`. M7 an unlisted `carrier.send` added in
`remote/session.rs` → `sse_and_ws_sites_exact`. M8 `rebuild` keeps stale entries / M9 `get` answers a
missing key → `missing_or_stale_key_is_unstamped`. M10 no stamp for business events → `emit_stamps_ws`.
