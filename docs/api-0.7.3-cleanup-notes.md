# 0.7.3 cleanup: delta for orchestrator-api.md

What slice C built (branch `api-073c`), for the owner of `orchestrator-api.md` (and the
phone companion app's authors) to fold in. Design: docs/api-design.md §8 "No PC paths in
queue items", "Event size, as built", "Probing client ids"; phone-client-protocol §4, §8,
§9, §10.

## Breaking for a phone: queue item attachments and `hash_v` 4

- **`path` is gone from v1.** A queue item's `attachments` are **file names** everywhere v1
  serves one: `GET …/queue`, `GET …/queue/{item}`, `/state`'s queue, `/snapshot`'s
  `pending`, a Needs you entry's `queue`. In the `item_created` event the attachments are
  `{name, sha256, size, width, height, image}` objects **without `path`**. 0.7.2b served the
  full PC path in all of these. Fetch the bytes as before:
  `GET …/queue/{item}/attachments/{name}`.
- **New `hash_v` 4** for every new item. `payload_hash` recipe: as before (`part` = u64
  little-endian length, then the bytes) up to and including the `hash_v ≥ 3` part
  (`v3` `part(tldr)`), then for `hash_v ≥ 4` the bytes `v4`, then the command part (if any),
  then per attachment, in order, `part(file name)` and the raw 32-byte SHA-256 of its bytes
  (or the bytes `<missing>`). Before `hash_v` 4 the attachment part was `part(PC path)`.
- **New refusal: `409 old_hash_version`** on `POST …/queue/{item}/decision`, the batch
  route `POST …/queue/decisions` (per item, as its other refusals) and
  `POST …/queue/{item}/revisions` for a `hash_v` 2 or 3 item **that has
  attachments** (its hash covers PC paths the phone no longer sees). Same code and shape as
  the `hash_v` 1 refusal; the message differs. Nothing runs and the nonce isn't used. The
  user decides such an item in the window. `hash_v` 2 and 3 items without attachments are
  signable as before.
- **Vectors:** `docs/api-vectors.json` → `payload_hash.items` 7–9 are items 4–6 at
  `hash_v` 4, attachments given as `{name, sha256}` (the files are the ones in
  `attachment_files`). Items 1–6 are unchanged. A `hash_v` 3 hash never matches its
  `hash_v` 4 twin.
- **Attachment names are unique per item.** Since the hash covers names, `queue_item` (the
  agents' MCP tool) refuses an item with two attachments of one file name (an error to the
  agent; nothing is queued). A phone never sees such an item.
- The legacy `/api/business/*` feed is unchanged here: its items keep `path` (token auth,
  retiring), and its `payload_hash` for a `hash_v` 4 item follows the new recipe.

## Legacy business feed: the same event size bound as v1

`/api/business/{ws}/events` sent whole hub lines. It now has v1's bound: an `item_created`
item too large for the phone gets `too_large: true` with its strings clipped; any string
over 8,000 bytes is clipped, with `fields_clipped: true` on the event; an event still over
768 KiB is replaced by `resync` (`{"event":"resync"}`). Shapes are otherwise the legacy
ones (no `tainted` lists, no path changes). The JSON is re-serialised, so key order may
differ from before.

## Wire prefix

The legacy signed strings keep their prefix exactly as in `api-vectors.json` → `legacy`
(accepted on the wire for compatibility; the legacy vectors are unchanged). Code and docs
describe it generically as the phone companion app's legacy prefix.

## Doc corrections (from the API samples run, 26ba58d)

- **`thread_changed` is never sent** (no code path emits it). It stays reserved in the
  event table; a client should ignore it.
- **An unknown client gets `401 bad_signature`** (or `bad_auth_header` for a malformed
  header), never `unknown_client`, which isn't sent from 0.7.2b. The docs already said so;
  no change.
- **`tainted` has two forms, by design:** a message (an entry of `messages` and the
  `message_created` event) carries `origin` and a **boolean** `tainted`; every other object
  carries `tainted` as a **list of field names**. The code is unchanged; the message object
  and `message_created` lines now say "boolean" explicitly.

## Accepted residual (no change in 0.7.3)

For a known client id, a keyless caller can still tell it exists from checks that come
before the signature (an intent body's format, the grant, the decisions switch; a request
body over the route's cap) and from upload time. A revoked id isn't told apart from a live
one. Fix, a candidate for a later release: move §1.6's pre-signature checks after the
signature (an auth reorder, its own Opus-high slice).

Also accepted (review-073c LOW, src/api/mod.rs `client_proof_literals_are_only_the_known_sites`):
the source scan matches tokens as text, so a comment or whitespace inside a token (e.g.
`Self /* */ {`) gets past it. It is a lint that catches honest mistakes, not the guard: the
guard is that `ClientProof`'s fields are private to auth.rs, plus the compile-fail probes.

## Tests

`hash_v4_covers_attachment_names_and_bytes_not_pc_paths`, `a_v3_hash_never_verifies_as_v4`,
`api_vectors`, `no_v1_body_carries_a_filesystem_path` (its exception removed),
`item_created_carries_no_attachment_path`, the `old_hash_version` cases in
`a_signed_decision_approves_with_the_signed_hash_and_later_changes_void_it`,
`the_legacy_feed_has_v1s_event_size_bound`, `client_proof_literals_are_only_the_known_sites`
(review-072b2-s2b-rr1 LOW: no `Self { … }` literal in auth.rs, no macros in src).
