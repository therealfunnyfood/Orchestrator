# P2 iroh carrier: handoff (2026-12-12)

Branch `sw2-p2` off main 94d6482. Plan: docs/plan-shared-workspaces-v2.md P2; deviation in §0 "P2 deviations".

## What landed
- `Cargo.toml`: `iroh = "=1.7.0"`, no default features, `tls-ring`; dev-dep adds `test-utils` (local test relay,
  relay-cert switch). 1.6→1.7 API used here is unchanged (`Endpoint::builder(presets::Minimal)`, `max_tls_tickets`,
  `clear_ip_transports().bind_addr`, `Incoming::accept`, `connect_with_opts`); 1.7's `presets::Minimal` now just sets
  `iroh_relay::tls::default_provider()`. Cargo.lock: the only in-place bumps are form_urlencoded 1.2.2→1.2.3
  and url 2.5.8→2.5.9; everything else is new iroh dependencies.
- `src/remote/iroh_carrier.rs`: `IrohCarrier` (one bi-stream, ALPN `orch-link`). A reader task feeds an mpsc (recv
  cancel-safe); the prefix is checked against `FRAME_MAX` before the body is allocated. Drop finishes the stream and
  lingers ≤ 2 s for the last frame before closing.
- `src/remote/endpoint.rs`: `bind` (discovery never configured, `max_tls_tickets(0)`, loopback-only option, fixed
  port retried ≤ 3 s on restart, only while it is busy (AddrInUse)), `dial`, `accept_loop` (I18 starts here: ≤ `preauth_total` connections between QUIC
  handshake and acceptor, the rest refused; stream must open within the handshake deadline), `Link` (up/down
  lifecycle, key read only on bring-up). Built and tested, **not started by the app** (V1, see deviation).
- `Down::Res.retry_after: Option<u64>`: only the reply's `Retry-After` (whole seconds); `deny_unknown_fields` kept.
- `App::link_node_key` (`AppKey::PeerNode` = `LINK_NODE_KEY`, vault/DPAPI): made on first use; an unreadable stored
  value is an error, never replaced. cfg(test) until V1.

## Deviation (orchestrator decision)
`mod remote`, `Transport::Peer` (+ arm), `link_node_key`, `AppKey::PeerNode` stay `#[cfg(test)]`, each marked
`// V1 removes this cfg(test)`. Tripwire `remote::iroh_tests::v1_owns_the_cfg_test_removal` fails once any marker
moves; V1 checklist line is in the plan's V1 section.

## Size gate
Release exe 19,461,632 → 29,948,416 bytes (+10.49 MB, gate 15 MB), measured with the cfg removed and `Link` started
from main.rs in an uncommitted scratch change, reverted byte-identical (`git checkout` of main.rs, api/mod.rs).

## Tests (all bind 127.0.0.1 only)
`remote::iroh_tests::{iroh_dial_frame_round_trip, pinned_node_id_mismatch_refused, old_version_gets_update_needed_over_iroh,
zero_rtt_off, endpoint_down_when_nothing_needs_it_and_restart_rebinds, accept_loop_caps_pending_handshakes,
relay_only_dial, reader_refuses_an_over_cap_prefix_before_allocating, v1_owns_the_cfg_test_removal}`,
`remote::session::tests::res_carries_retry_after_and_no_other_header` (seen red first),
`app::app_keys_tests::link_node_key_is_made_once_kept_and_never_silently_replaced`.

## Mutations (each run, each failed its test, file restored and compared)
M1 carrier reports another node id → round_trip; M2 dialer keeps TLS tickets (0-RTT on) → zero_rtt_off; M3 versioned
ALPN `orch-link/1` → old_version_gets_update_needed_over_iroh; M4 accept-loop cap +100 → accept_loop_caps; M5 reader
cap `usize::MAX` → reader_refuses_…; M6 another header as Retry-After → res_carries_retry_after_…; M7 unreadable node
key replaced → link_node_key_….

## Open / for V1
- Pinned-id refusal on dial is iroh's TLS (no code of ours to mutate); the test covers it, M1 covers our side.
- `relay_only_dial` waits for `ep.online()`; both endpoints are loopback, so iroh may upgrade to a direct path after
  the relay dial (the dial itself has no direct address).
- Relay setting (public / URL / none → `BindCfg.relay`), the app `Directory`, the "needed" predicate, the firewall
  announce before first bind: V1.
