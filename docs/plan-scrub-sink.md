# Plan: one output scrubber sink (rewrite-candidates #5), at main 2680a21, 2026-12-12 (rev 3.1)

Status: PLAN rev 3. Rev 2 answered the Opus HIGH plan review (2 HIGH / 7 MED / 6 LOW). Rev 3 answers the rev-2
re-review (`rereview-plan-scrub`: 1 HIGH / 3 MED / 3 LOW; newest section of `docs/review-log-scrub.md`). §10 maps
every finding of both rounds to its fix. Rev 3 got PASS-WITH-NITS (`rereview2-plan-scrub`, 4 LOW + nits);
rev 3.1 folds those in (§10). Ready to build.
Line ranges are at 2680a21. Builders STOP AND ASK if a range moved beyond recognition, a guard can't be an exact
allowlist, or the §2.2 table can't be met byte for byte.

## TL;DR

- Most output paths already redact. The gaps:
  1. Streamed deltas go on the hub bus redacted per chunk (`events.rs:178`). Every subscriber has to add its
     own stateful scrubber.
  2. `orchestrator.log`, the task logs, the Brain log, `ledger.csv` and the fake notification log go to disk
     with no redaction at the writer.
  3. The cut scan has idiom gaps, and "shape before redact" has no guard.
  4. Tests depend on the process-global vault.
- Fix: new `src/scrub.rs`, with:
  - an injectable `Secrets` handle (vault, plus the API token and MCP secrets that only v1 scrubs today);
  - **one producer-side `StreamScrub` inside the Hub**, so the bus only ever carries safe text;
  - `Hub.tx` made private, so the compiler enforces that every send goes through the Hub;
  - one line appender that redacts;
  - exact-line source scans.

  Fail closed throughout.
- SW2 relation, option **(b)**: K1–K4 ship first, and SW2 A4 builds on them. K **merges before SW2 B0** (Wave
  B's first slice). Its only shared files with SW2 Wave A and Brain v2 are one-line test edits plus disjoint
  ranges. §7 sets a serial merge rule with both.
- ETA and cost: §8 (unchanged in rev 3).

## 1. Look-around: every output path (at 2680a21)

R = redacts at or before the sink; cut order = ok (cut after redact) or BUG.

| # | Path | file:line | R? | Cut | Scope / notes |
|---|---|---|---|---|---|
| 1 | Transcript + window live line | `events.rs:109-150` `emit`, `:133` redact whole line, file `:135`, `tx.send` `:144` | R whole | ok | In (K2: Hub's set). Fields cut before `emit` are guarded by the cut scan |
| 2 | Transient events, deltas | `events.rs:178-180` `broadcast`; deltas from `translate` `:263-291` | R **per chunk** | — | **In, K2 (the main gap)** |
| 3 | Window `/ws` | `web.rs:206-252` `ws_lines`, `:254-275` `pump` (TurnScrub, hold `vault::max_len()-1`, lag `:265-271`) | R stateful (vault only) | ok | In (K2): redaction moves to the producer; drop/gap rules stay (§2.2) |
| 4 | v1 SSE | `api/v1_events.rs:137-180` `DeltaScrub`, `:239` subscribe, `:279-291` flush, `:300-312` lag | R stateful (vault + token + MCP) | ok | In (K2): same |
| 5 | Legacy business SSE | `web.rs:663-695` `feed_events` | R per event | `bound()` after | In (bus is safe). Business events only, no deltas |
| 6 | v1 JSON replies | `api/v1.rs:387-398`, `api/v1_intents.rs:177-184`, `api/v1_routes.rs:91-94` (`v1_scrub` whole body) | R | ok (`clip_fields`/`served_text`) | Already ok. `Reply::Raw` = media/304/etag |
| 7 | Legacy `/api/*` (about 70 routes, `web.rs:98-190`) | guard `web.rs:65-82`: Host must be loopback, token required | partly | — | **Out of the union scrub, bounded audit in K3** (§3): its callers are the window and local agents, which already hold the token (MCP config `app.rs:2613`, preview URLs `app.rs:763`, `mcp.rs:1320-1335`). Scrubbing the token would break preview URLs |
| 8 | Audit chains | `app.rs:4517-4528`, `app/clients_app.rs:306-312`, `app/setreq_app.rs:553-566` → `queue::audit_append` `queue.rs:380-428` | R whole line | ok | In: K4 pins the 3 callers, and each must redact in its body |
| 9 | Notifications | `notify.rs:72-76` `summary_line` → toast `:111`, push `:120`; held digest `app/digest_app.rs:30-33` | R | ok | Already ok |
| 10 | Fake notification log (test instance) | `notify.rs:44-48` | R upstream (`summary_line`) | — | In (K3): via `scrub::append_text`, so the scan has no exception |
| 11 | `tell_user` | `mcp.rs:1412` → `app.rs:1848` → `emit` | R | — | Already ok (#1) |
| 12 | Nudges, reports, summaries | `app.rs:289-300` `clip_chars`/`final_report`; `events.rs:705-720` | R | ok | Already ok (94 helper sites) |
| 13 | Brain notes | `brain.rs:~640-662` `redact_field` | R | ok | Already ok; Brain v2 keeps it |
| 14 | Brain log | `brain.rs:669-678` | **no** | — | In (K3) |
| 15 | `orchestrator.log` | `config.rs:451-457` `log_line` (22 callers, e.g. `app.rs:3553` ssh output) | **no** | — | **In (K3)** |
| 16 | Task logs | `tasks.rs:318-324`, `:346-355` (from `plan_exec.rs:436, 453`) | **no** | — | **In (K3)**. Multi-line entries: redact each line, then flatten |
| 17 | `ledger.csv` | `app.rs:4195-4201` (thread name + tag) | **no** | — | In (K3): `append_text`. The caller keeps the format, the `needs_newline` prefix and the `row.ledgered` update, so the CSV bytes are unchanged when there's no secret |
| 18 | `local-ai/server.log` | `local_supervisor.rs:577` (child stdout/stderr through `Stdio` to a `File`) | no | — | **Out**: the child writes it directly, and scrubbing would need a pipe pump on the local-AI hot path. Read only by the user ("see server.log", `:599`) and by tests. Listed in §9 risks; K4 allowlists the exact `File::create` line |
| 19 | MCP SSE replies to agents | `web.rs:869, 878` | no | — | **Out**: tool replies go back to the calling agent. Some must carry values on purpose (approved-action secrets via `Vault::get`). Exact-line allowlist |
| 20 | WS `Message::Text` | `web.rs:262, 270` | bus lines | — | In: only bus lines (safe after K2) and the fixed resync. Exact-line allowlist |
| 21 | Cross-workspace messages | `app/xws_app.rs` (6 redact calls) | R | ok | Already ok |
| 22 | Agent → agent | `app.rs:1326-1360`, `:1880` | no | — | Out: same trust zone. The echo goes through #1; SW2's Guest profile covers cross-trust |
| 23 | Image-gen stderr | `imagegen.rs` (shown via `redact_clip`) | R | ok | Already ok |
| 24 | Inbox, state.json, window IPC | `inbox.rs:38-72`, `store.rs`, `main.rs` ipc | — | — | Out: the user's own input and store, not an egress |
| 25 | stderr (21 `eprintln!`) | pipeline_watch, local_supervisor, main | no | — | Out: a GUI app with no console |

**Cut idioms.** `cut_scan_tests` (`vault.rs:651-924`, `is_cut` `:799-807`, about 90 ALLOWED rows, stale-entry
check `:838`). `code_lines` already joins statement-split chains (`vault.rs:776-777`). Residual gaps and their
rules are in §2.3.

**Global vault.** `vault::VALUES` (`vault.rs:38`) is process-global (review-log-app "Recurring bug patterns").

## 2. Design

### 2.1 `src/scrub.rs` (new)

- `SecretSet { pats: Vec<(tag, raw, escaped)>, max_len }` is an immutable snapshot. Vault values ≥ 6 bytes are
  tagged `[secret:NAME]`. The API token and each MCP secret are kept only at **≥ 16 bytes**, the `v1_scrub`
  floor (`app/v1_app.rs:320`), and tagged `[redacted]`. `max_len` is the longest raw or escaped form.
- `Secrets` is the handle, with typed keys (review N4):
  `{ source: Global | Fixed(Vec<..>), api_token: Option<String>, mcp: Mutex<HashMap<String, String>>, mcp_gen,
  cache: RwLock<(vault_gen, mcp_gen, Arc<SecretSet>)> }`.
  - The API token is a constructor argument (`Secrets::new(source, Some(token))`). It's immutable, there is no
    setter or remover, and no thread key can reach it. So a thread named `token` can't replace or drop it.
  - MCP secrets are keyed by thread key in their own map, with `mcp_set(key) -> String` (generate, store and
    return; replaces), `mcp_drop(key)` and `mcp_ok(key, given)` (constant time).
  - **`mcp_gen` ordering (rev-3 LOW):** `mcp_set` and `mcp_drop` change the map and **then** bump `mcp_gen`,
    both inside the map's `Mutex`. The bump comes **after** the secret is stored, never before. `snapshot()`
    reads `mcp_gen` **before** it reads the map. A race can only tag the cache with an older generation, so
    the next call rebuilds. A new turn's MCP secret is never missing from a snapshot tagged with its
    generation.
  - **One source:** this map replaces `App.mcp_secrets` (`app.rs:451`, `:579`), so the field is removed.
    `App::mcp_secret` (`:2631-2638`), `mcp_turn_end` (`:2620-2622`) and `mcp_secret_ok` (`:2641-2645`) become
    one-line calls on `app.secrets`. `v1_scrub` (`v1_app.rs:316-326`) reads the Hub's snapshot instead of the
    map. **`v1_secret_max_len` (`v1_app.rs:305-314`) is deleted in K2, not migrated** (rev-3 LOW). Its only
    caller, `v1_events.rs:144`, goes away with the consumer hold, and a dead fn would fail `clippy -D
    warnings`. Nothing else reads the map, so there is nothing left to keep in agreement.
- **Generation (review N1):** `VALUES` has one writer, `Vault::refresh_values` (`vault.rs:222-246`). It's called
  by `load` (`:196`) and all 6 mutators (`:276, 288, 308, 320, 347, 358`). The global `VAULT_GEN: AtomicU64` is
  bumped **inside `refresh_values`, while the `VALUES` write lock is still held**, after the list is written. A
  later mutator gets the bump for free.
  - `snapshot()` reads the generation **before** it reads `VALUES`. A race can only leave the cache tagged with
    the older generation, so the next call rebuilds. It never pairs new values with a stale tag.
  - This covers the code that redacts before `Vault::load`: `hub.mark_interrupted()` emits at `app.rs:546`,
    before the load at `:547`, and after K3 `config::log_line` redacts at `main.rs:1022`, before `App::new`.
    Both cache a gen-0 empty set. The load bumps the generation, so the next redaction rebuilds with the
    vault's values.
  - Tests use `Secrets::fixed(..)`, which never reads the global (review M2).
- `vault::redact`, `redact_clip`, `redact_line` and `max_len` become one-line delegates over
  `Secrets::global_vault_only()`. So the 94 helper sites behave **exactly as today** (vault only, no token). Only
  the Hub's injected set is the union (§2.2). `redact_clip`'s body moves to `scrub::clip` unchanged.
- `StreamScrub` is `TurnScrub` (`events.rs:400-560`) moved unchanged: ctx, part, LRU 64, notes, `skip_ctx`.
- `append_text(path, text: &str) -> io::Result<()>` (review L-a: replaces rev 2's `append_lines` + `Stamp`). It
  redacts the whole text the caller formatted, then appends exactly those bytes (`create(true).append(true)`).
  It doesn't stamp, flatten or add a newline. Each writer keeps its own format, so the bytes match today's by
  construction when nothing is redacted:

  | Writer | Caller builds (unchanged from today) | Stays at the caller |
  |---|---|---|
  | `config::log_line` `config.rs:451-457` | `"{%Y-%m-%d %H:%M:%S} {line}\n"` | errors ignored |
  | `tasks::log_line` `tasks.rs:318-324` | `"{%Y-%m-%d %H:%M} {one_line(redact(line))}\n"` | `?` on the Result (L2) |
  | `tasks::append_task_log` `tasks.rs:346-355` | one string, each line `"{ts} {one_line(redact(l))}\n"` | `LOCK`, `prepare`, `?` |
  | `Brain::log` `brain.rs:669-678` | `"- {%Y-%m-%d %H:%M} {line}\n"` | the symlink refusal (`:672`), before the call |
  | fake notify log `notify.rs:44-48` | `"{%Y-%m-%d %H:%M:%S}\t{kind}\t{title}\t{body}\n"` (tabs kept) | `FAKE_LOG` lookup |
  | `ledger.csv` `app.rs:4195-4201` | `"{prefix}{line}"`: `prefix` is `"\n"` when `needs_newline`, and `line` already ends in `\n` | the `is_file` check, the `needs_newline` read, and `row.ledgered = row.cost_usd` on `Ok`. Note: `append_text` opens with `create(true)` where today's open doesn't create. That's harmless, because the caller's `is_file` check runs first |

  The task writers redact **each line before `one_line`** (redact then shape). `append_text` redacts the whole
  text again, which is harmless and keeps the writer scan simple. Today's ledger only skips the
  `row.ledgered` update when `open` fails; rev 3 also skips it when the write fails. That's a deliberate small
  tightening: a failed write isn't counted as booked. The file bytes are the same.
- **Fail closed:** a poisoned `Secrets` lock makes `redact` return `"[text hidden: scrubber unavailable]"`. A
  poisoned stream state drops the delta, logs once, and the turn sends no more deltas (as after a lag). A
  non-JSON line is never sent (as today, `web.rs:~213`).

### 2.2 The bus sink (the choke point) and the one hold/flush/drop table

- **`Hub.tx` becomes private** (`events.rs:19`), with a new `Hub::subscribe()`. Only `emit`, `broadcast` and the
  stream sink send, and the compiler enforces it (review H1). Every site that touches `hub.tx` today was
  re-counted at 2680a21 (review N3). Each is a one-line edit, `.tx.subscribe()` → `.subscribe()`, except
  where noted:
  - **Production (3):** `web.rs:255, 668`; `api/v1_events.rs:239`.
  - **Test `.tx.subscribe()` (25 lines in 12 files):**
    - `api/legacy_tests.rs:106`
    - `api/pairing_tests.rs:49, 324, 765`
    - `api/v073_settings_tests.rs:153, 432`
    - `api/v1b2_tests.rs:285, 365`
    - `api/v1_events.rs:396` (its test mod)
    - `api/v1_tests.rs:443, 503, 641`
    - `app/clients_app.rs:1053`
    - `app/needs_app/tests.rs:297, 324, 357, 377, 427, 450`
    - **`app.rs:7227, 7324`**
    - **`mcp.rs:2310, 2379`**
    - `preview/mod.rs:921`
    - `vault.rs:588`
  - **Other test uses (3 lines, 13th file `web/ws_tests.rs`):** `:28, 47` `receiver_count()` → a new
    `#[cfg(test)] Hub::receiver_count()`; `:515` raw send → `#[cfg(test)] Hub::inject_raw_for_test`.
  - So K2 **does edit `mcp.rs`** (2 test lines) and `app.rs` test lines. §7 has the merge rule.
- `Hub::with_secrets(dir, media, Arc<Secrets>)` is used by `App::new` (`app.rs:545`). The App builds `Secrets` at
  `:544` with the `token` argument of `new()` and keeps the same `Arc` as `app.secrets` (one source, N4). `Hub::new` (tests) uses
  `Secrets::global_vault_only()`. `emit` and `broadcast` redact the whole event with the Hub's set.
- `translate`, `turn_start` and `turn_end` **keep their signatures**, so callers at `app.rs:1182, 1195, 1672,
  2186` (the last two inside SW2-fenced ranges) are untouched.

**The table** (P = producer, the Hub; W = `/ws` consumer rule; V = v1 consumer rule). "Byte-identical" means
identical frames to 2680a21 when the Hub's set equals the set that consumer scrubbed with at 2680a21 (review N2):
- **v1 goldens** run with the **union** set (vault + API token + MCP secrets). That's what `v1_scrub`
  (`v1_app.rs:316-325`) and its hold (`v1_secret_max_len`) use today, so v1 is byte-identical as shipped.
- **/ws goldens** run with a vault-only `Secrets::fixed(.., api_token: None)`, the set /ws used at 2680a21.
- In production /ws gets the union set, so only its delta chunk boundaries move (larger hold, L4). The
  concatenated text and every frame shape stay the same (`union_hold_chunking_only`).

| Event | P today | P after K2 | W after K2 (== /ws today) | V after K2 (== v1 today) |
|---|---|---|---|---|
| `content_block_delta` with a running turn | broadcast raw-ish (per-event redact) | `StreamScrub.push_part(thread, turn, part, n)`; broadcast `{kind:delta,…,text:sent}` only if `Some`; empty `sent` is still broadcast (keeps `n` contiguous, as the consumers send it today) | pass. Gap rule kept: `n != last+1` and `n != 1` → drop, and the turn sends no more | pass. Same gap rule (kept in the slimmed `DeltaScrub`) |
| delta with **no running turn** (`translate:276-284`, no `turn_id`) | broadcast | **drop, never broadcast** | (dropped today: no `turn_id`) | (dropped today: no `n`) |
| `message_start` → `draft_reset` | broadcast | broadcast unchanged. No flush. The part change at the next delta turns the held tail into ctx (`push_part`) | mark `(thread, turn, current part)` dropped. Any later delta of that part (incl. the end flush) is dropped | ignore (not a v1 event) |
| saved `text` (`emit`, `kind:text`) | emit | emit unchanged. **No P reaction** | mark `(thread, turn, part)` dropped (today: `draft_reset` → ctx) | ignore |
| `turn_end` → `turn_ended` | broadcast `turn_ended` | first `StreamScrub.end` → if `Some((part, n, text))`, broadcast `{kind:delta, thread, turn_id, n, part, text, flush:true}`; **then** `turn_ended` | flush delta: **forward only if the turn is tracked and `n == last+1`** (review N2). Not tracked = joined mid-turn, gapped, lagged or evicted (today `end` returns None) → drop. Also drop if its part is marked dropped (the normal case: saved text came first → nothing, as today). Else re-serialize in today's exact shape `{kind,thread,turn_id,n,text}` (no `part`/`flush`). Then forget the turn | **same gap rule** (tracked and `n == last+1`; untracked = joined mid-turn, gapped, lagged, evicted, or the grant was lost so `visible()` hid its deltas → drop). Else pass as `turn_delta` (`visible()` strips `flush`) when `turn_delta` is wanted, as today `:288`. Then forget the turn |
| bus lag (consumer side) | — | — | `lagged()`: open turns send no more, `resync` | same, `resync` |
| new turn (`n == 1`) | — | `push_part` resets the key (unchanged) | reset its marks for the thread | — |

W keeps a small `WsDraft` and V a `GapTrack`. Neither redacts. `TurnScrub`'s use in `web.rs`/`v1_events.rs` is
deleted, not duplicated. Golden tests pin each row (§4).

**Bounds (review L-c):** both trackers are per feed, keyed `(ws, thread, turn)`.
- `GapTrack` holds `last_n`. `WsDraft` holds `last_n`, `part` and `dropped_upto: u64` (the highest dropped part,
  not a set), so each entry has a fixed size.
  - `part` is the part of the last delta seen; /ws deltas carry `part` from `translate`.
  - At `draft_reset` or saved text, W sets `dropped_upto = part`: it marks the current part (rev-3 LOW).
  - A flush whose `part <= dropped_upto` is dropped.
- An entry is removed at its turn's flush or `turn_ended`, whichever comes first, at `n == 1` of a new turn on
  the thread, and on lag (all cleared).
- Each tracker caps at `SCRUB_TURNS_MAX` (64) entries, least recently used out, as `TurnScrub` does today. An
  evicted turn's next delta or flush fails the gap rule and is dropped (fail closed). Each eviction logs one
  note.

Turn keys the producer never saw end, from a crashed CLI, are bounded the same way: `StreamScrub` keeps its
LRU 64.

### 2.3 Guards (exact-line source scans, in `scrub.rs` tests)

- `hub_tx_is_private`: `events.rs` declares `tx:` without `pub`. Backstop to the compiler.
- `sse_and_ws_sites_exact`: every `Event::default()` and `Message::Text(` in non-test src matches one of the
  exact trimmed lines listed: `v1_events.rs:192, 194, 259, 310`, `web.rs:262, 270, 685, 687, 694, 869, 878`
  (the last two out of scope, reason recorded). A new site fails until it's reviewed and listed. No substring
  matching.
- `text_writers_go_through_scrub`: the pattern covers `append(true)`, `File::create(`, `fs::write(`,
  `writeln!(`, `write!(` and `.write_all(` on non-test lines. Every hit must be an exact listed line with a
  reason (binary or JSON state files via `durable.rs`, media, settings, worktree files, the transcript and media
  index in `events.rs`, `queue::audit_append`, `local_supervisor.rs:577` out of scope). Expect about 40 rows,
  built from the grep at K4 start. Text logs must call `scrub::append_text`.
- `one_mcp_secret_store`: no `mcp_secrets` identifier in non-test src outside `scrub.rs` (review N4).
- `audit_append_callers`: exactly `app.rs` `audit`, `clients_app.rs` `app_audit` and `setreq_app.rs`
  `setreq_audit`. Each fn body must contain a `redact(` call before the `audit_append(` call.
- **Cut scan** (moved from `vault.rs:651-924`; the stale-entry check stays). The added rules tell the cases
  apart:
  - Precision formats: flag `:.*}`, `:.name$}` and any precision **≥ 5**. All 78 precision formats at 2680a21
    are `.0`–`.4` on floats, so there are 0 new rows. Residual: a `{s:.3}` on a string slips through (§9).
  - `skip(`, `skip_while(`, `take_while(` and `rev().take(` only on a `.chars()`/`.char_indices()`/`.bytes()`
    chain that doesn't end in `.count()`, `.all(` or `.any(`. That's 2 new rows: `local_eval.rs:688` (a parsed
    name, only matched) and `test_scan.rs:23` (indent).
  - One-line `#[cfg(test)]` items are skipped correctly (fixes the `vault.rs:476` LOW).
  - Allowlist entries match the exact trimmed line, not a substring.
  - Not catchable by text: a cut through an intermediate variable. Listed in §9; the review checklist covers it.
- `shape_before_redact`: flag a `redact(`/`redact_line(`/`redact_clip(`/`clip_chars(`/`clip(` call whose
  argument (in the joined chain) contains `.lines()`, `split_whitespace`, `one_line(` or `replace(` with `'\n'`
  or `['\n'`. 0 hits at 2680a21. Not catchable: shaping into a variable first (§9).

## 3. Parts (files and ranges at 2680a21)

| Part | What | Files (ranges) | Builder / review |
|---|---|---|---|
| **K1 core** | `scrub.rs`: SecretSet, Secrets (typed token + MCP map), redact, clip, StreamScrub (moved), append_text; vault delegates; generation bumped in `refresh_values` | new `src/scrub.rs`; `src/vault.rs:36-160` (delegates, `VAULT_GEN`), `:222-246` (`refresh_values`: bump under the write lock; **no** mutator edits); `src/events.rs:400-560` (TurnScrub → `pub use`); `src/app.rs:451` (remove `mcp_secrets`), `:544-546` (`Secrets::new(Global, Some(token))`, pass to the Hub, keep as `app.secrets`; below SW2 A1's 600-640), `:579` (remove the field's init), `:2620-2622` (`mcp_drop`), `:2631-2645` (`mcp_set`, `mcp_ok`); `src/app/v1_app.rs:305-326` (read the Hub's snapshot); `src/main.rs` mod list (`mod scrub;`, alphabetical after `schedule`, away from Brain v2 S1's `mod brain_dedupe;`) | Opus / Opus HIGH |
| **K2 bus sink** | private `tx`, `subscribe()`, producer StreamScrub, §2.2 table, slimmed consumers with bounded trackers | `src/events.rs:16-40, 105-180, 263-291`; `src/web.rs:206-275`; `src/api/v1_events.rs:137-180, 239, 270-312`; the 28 test lines in 13 files listed in §2.2, incl. **`mcp.rs:2310, 2379`** and **`app.rs:7227, 7324`** (one line each) | Opus / Opus HIGH |
| **K3 file sinks + bounded legacy audit** | `log_line`, task logs, Brain log, ledger and fake log through `append_text` (formats per the §2.1 table); legacy `/api` audit | `src/config.rs:451-457`; `src/tasks.rs:318-355`; `src/brain.rs:669-678`; `src/notify.rs:44-48`; `src/app.rs:4195-4201`; audit notes in `docs/scrub-legacy-audit.md` | Opus / Opus HIGH |
| **K4 guards** | the §2.3 scans; cut scan moved | `src/scrub.rs` tests; `src/vault.rs:651-924` (moved out) | Opus / Opus HIGH |

**K3 legacy audit, bounded (review M6).** It's a 2-hour timebox and makes no per-route code changes:
1. A test pins the guard: non-loopback Host → 403, no or bad token → 403 (if one exists, cite it).
2. A one-pass table of the ~70 routes: handler → returns stored free text? → written through emit, audit or
   redact? (A grep of `Json(` returns per handler.)
3. Any route returning free text that bypasses redaction at write is filed as a follow-up task, not fixed in K3.

The union scrub isn't applied to legacy replies (row #7). There's no router layer, which keeps clear of Brain v2's
`web.rs:152`. If step 2 finds a route that puts a **vault value** in a reply, stop and ask.

**Order:** K1 → (K2 ∥ K3) → K4. K2 owns `web.rs:206-275`; K3 touches no `web.rs` code. Each part gets:
- a failing test first;
- a wiring audit (each new item: who calls it, file:line, which test proves it);
- a review in `docs/review-log-scrub.md` listing every hash, and a diff-only re-review of any fix.

## 4. Tests

- **K1:**
  - `redact_matches_v1_scrub` (golden vs the old `v1_scrub` on 50 strings, local `Secrets::fixed`);
  - `vault_delegate_unchanged` (the 94-site behaviour: no token tag);
  - `extras_floor_16`;
  - `mcp_secret_dropped_at_turn_end` (snapshot shrinks);
  - `replaced_mcp_secret_drops_old` (the `mcp_set` replace);
  - `clip_cuts_after_redacting_at_every_point` (moved);
  - `stream_scrub_*` (moved from `events.rs:835-930`, on local sets);
  - `hold_is_longest_minus_one` (local set with a unique longest secret);
  - `poisoned_set_hides_text`;
  - `append_text_writers_golden`: all **6 writers** (`config::log_line`, `tasks::log_line`,
    `append_task_log`, `Brain::log`, the fake notify log, `ledger.csv` with and without `needs_newline`) write
    exactly 2680a21's bytes for secret-free input (fixed clock), including tabs and the ledger's newline;
  - `snapshot_before_load_then_load_redacts` (review N1): redact a text holding a **unique** secret value
    (caches a snapshot without it), `Vault::load` a scratch vault holding that value, then redact again →
    tagged. The test asserts on the unique value only. It doesn't assume gen 0 or an empty set, because
    `VALUES` only grows under `cfg(test)` and other tests bump the generation (rev-3 nit). Also run through a Hub: `emit` before the load,
    `emit` after it → the second line is redacted;
  - `mcp_gen_after_store`: snapshot, `mcp_set(k)`, snapshot → the new secret is redacted. A threaded variant
    (one thread `mcp_set` in a loop, one thread snapshot + redact) never sees a snapshot whose `mcp_gen` is
    current but lacks that generation's secret (rev-3 LOW);
  - `mutator_refresh_bumps_generation`: `set_key`/`clear_key` (`vault.rs:347, 358`) → the next snapshot sees
    them;
  - `thread_named_token_keeps_api_token` (review N4): `mcp_set("token")`, then `mcp_drop("token")` → the API
    token is still redacted on the bus and in `v1_scrub`;
  - `mcp_ok_constant_time_and_one_source`: `mcp_ok` accepts the stored secret and refuses others, and no
    `mcp_secrets` field is left in `App` (compile-level; the scan in K4 asserts the name is gone).
- **K2:**
  - `secret_split_never_on_bus`: subscribe to the bus; split at **every char boundary** over 1–4 deltas, for a
    plain ASCII secret, a **non-ASCII** secret, a secret with a **quote and a backslash** (escaped form longer
    than raw), the **API token**, an MCP secret, and a split **across a part boundary** (review L3).
  - one golden test per §2.2 row (`ws_golden_*` with the vault-only set, `v1_golden_*` with the **union** set:
    review N2): deltas, no-turn delta dropped, `draft_reset` then end → no ghost, saved text then end → no
    flush on /ws and a flush on v1, interrupted turn → flush on both, lag → resync;
  - gap-rule goldens for the flush (review N2), each on both /ws and v1: **joined mid-turn → no flush**, **lag
    then end → no flush**, gapped turn → no flush, evicted turn (65 open turns) → no flush, and v1 **grant lost
    mid-turn → no flush**;
  - `trackers_bounded`: 200 turns that never end leave ≤ 64 entries in `WsDraft`, `GapTrack` and `StreamScrub`;
  - `flush_before_turn_ended`;
  - `lagging_subscriber_gets_gaps_not_secrets`;
  - `union_hold_chunking_only` (with the token: same concatenated text, same frame shapes).
  - Existing `ws_tests`, `v1_stream_tests` and `a_secret_split_across_deltas_is_redacted` stay green unchanged.
- **K3:** `log_line_redacts`, `task_log_redacts_each_line`, `brain_log_redacts`, `ledger_redacts`,
  `fake_notify_log_via_scrub`, `legacy_guard_loopback_and_token` (if not already present).
- **K4:** each scan gets a planted-violation self-test (every idiom in §2.3, incl. `{t:.40}`, `{t:.*}`,
  `chars().skip(`, `take_while(` without `count()`, a split chain, a one-line `cfg(test)`, a shape-before-redact
  call), plus the stale-entry check.

## 5. Mutation checks (builder AND reviewer run them and list results)

| # | Mutation | Must fail |
|---|---|---|
| M1 | **Remove the sink:** `translate` broadcasts the raw delta | `secret_split_never_on_bus`, `ws_tests` split test, v1 split test |
| M2 | hold = max_len − 2 | `hold_is_longest_minus_one` |
| M3 | cut before redact in `scrub::clip` | `clip_cuts_after_redacting_at_every_point` |
| M4 | drop the flush at `turn_end` | `flush_before_turn_ended`, `v1_golden_interrupted` |
| M5 | flush after `turn_ended` | `flush_before_turn_ended` |
| M6 | API token or MCP secrets left out of the Hub's set | `secret_split_never_on_bus` (token / MCP cases) |
| M7 | remove redact inside `append_text` | the K3 leak tests |
| M8 | plant a raw `OpenOptions…append(true)` + `writeln!` in `tasks.rs` | `text_writers_go_through_scrub` |
| M9 | plant each gap idiom | cut scan / `shape_before_redact` |
| M10 | poisoned lock passes text through | `poisoned_set_hides_text` |
| M11 | add a 4th `audit_append` caller in `app.rs` | `audit_append_callers` |
| M12 | remove `redact` from `App::audit` | `audit_append_callers` + `audit_line_redacts` |
| M13 | make `Hub.tx` `pub` again | `hub_tx_is_private` |
| M14 | add an SSE `Event::default()` site in `web.rs` | `sse_and_ws_sites_exact` |
| M14b | add a `socket.send(Message::Text(..))` site in `web.rs` (review L-b) | `sse_and_ws_sites_exact` |
| M15 | flush (send held text) at `draft_reset` in the producer | `ws_golden_draft_reset_no_ghost`, `v1_golden_*` |
| M16 | broadcast a no-turn delta | `ws_golden_no_turn_delta`, a bus test `no_turn_delta_never_broadcast` |
| M17 | `mcp_drop` removed from `mcp_turn_end` | `mcp_secret_dropped_at_turn_end` |
| M18 | remove the `VAULT_GEN` bump from `refresh_values` (review N1) | `snapshot_before_load_then_load_redacts`, `mutator_refresh_bumps_generation` |
| M19 | W forwards a flush whose part is marked dropped (review L-b) | `ws_golden_saved_text_then_end`, `ws_golden_draft_reset_no_ghost` |
| M20 | W/V forward the flush without the gap rule (always forward) (review N2) | the joined-mid-turn / lag / gap / evicted / grant-lost flush goldens |
| M21 | the API token keyed in the MCP map (`mcp_set("token")` path reaches it) (review N4) | `thread_named_token_keeps_api_token` |
| M22 | tracker cap removed | `trackers_bounded` |

## 6. Live check (own instance only)

- **Setup:** `target\debug\orchestrator.exe`, scratch `ORCH_HOME`, hidden, low priority, in a Job Object we
  own. Fake CLI per `docs/live-test-cmd.md`: `--help` lists `--settings`; `cli_path` is written with
  `python -c` + `abspath` and checked before any message.
- **Secrets:** seed a vault secret into the scratch vault via `Vault::set` (an `#[ignore]` seeding test pointed
  at the scratch dir). It contains a quote and a non-ASCII char.
- **What the fake streams:** the vault secret split across 3 `content_block_delta`s, then **the API token**
  (read from the scratch `instance.json`) split across 2 deltas (review L6). It then fails a task verify step
  that echoes the vault secret.
- **Read:** `/ws` (token) and `/api/v1/events` (a test-paired client).
- **Grep for both raw values (and the vault secret's escaped form):** /ws frames, SSE frames, transcript jsonl,
  `orchestrator.log`, `notifications-fake.log`, `tasks/*/log.md`, `queue/audit.log`, Brain `log.md` and
  `ledger.csv`. Expect **0 hits**, with the tags present.
- Not in this check: `server.log` (out of scope, row #18).
- **Also:** confirm no real `claude.exe` ran. Evidence goes in the review log.

## 7. Overlaps and merge order

- **SW2 (`docs/plan-shared-workspaces-v2.md`):**
  - **Option (b).** K1–K4 merge **before SW2 B0** (Wave B's first slice, the `ws_of` sweep everywhere) and so
    before A4. They may build while S0 and Wave A build.
  - A4 shrinks to: scope stamping (`emit_stamps_ws`, `unstamped_event_never_reaches_peer`), `subscribe_all`
    (on the new private `subscribe`), and a `Guest` profile in `scrub.rs`. It drops "new scrub.rs",
    `split_secret_across_deltas_redacted`, `redact_before_cut_everywhere` and `no_raw_send_source_scan`; it
    extends `sse_and_ws_sites_exact` for Peer egress.
  - Tell the SW2 planner: amend the A4 row (§4) and the map (§6). A4's `clients_app.rs:1053` is test code. A5's
    `vault.rs:372-380` shifts after K1/K4 (the cut scan moves out, the delegates shrink `:36-160`), so re-quote
    it at A5 start.
  - **Disjoint** from S0 (tests/, routes.rs 402-420), A1 (store.rs 446-470, app.rs 368-372 / 600-640), A2
    (policy/, main.rs 1115-1121) and P1 (remote/, api/v1.rs 279-311, api/mod.rs; K edits neither).
  - **Correction (review N3): K2 edits `mcp.rs:2310, 2379`** (two test lines, `.tx.subscribe()` →
    `.subscribe()`). A3 edits most of mcp.rs. Rule: K2 and A3 merge serially. Whichever merges second does the
    merge-up below and re-points those two lines if A3 moved them. The SW2 plan's line 775 (was 741; "K doesn't edit
    mcp.rs") must change to say this.
  - The SW2 A3 row (l.758) also lists K as disjoint. It must name K2's two `mcp.rs` test lines and the serial
    merge. That handoff to the SW2 planner is still open.
  - K's app.rs lines (451, 544-546, 579, 2620-2645, 4195-4201, and tests 7227, 7324) lie outside the fenced
    1530-1837, 2084-2285, 3045-3134 and 4531-4545. B1's 2579 and 2761 bracket 2620-2645: B1 re-finds its lines
    after K1.
  - If Wave B is reached before K merges, B0 waits. Never build both.
- **Brain v2 (plan at `906b508` on `lessons-brain`; S1 is building now; order S1 → S2 → S4 → S3 → S5 → S6).**
  Its ranges:
  - brain.rs 15-17 and 800-822;
  - web.rs 152 and 805-806;
  - main.rs: the mod list (S1 `mod brain_dedupe;`), 132 and 242-258 (S2), and the `USER_OPS` length (S6);
  - config.rs settings struct (S4);
  - mcp.rs (S3, S6);
  - app.rs 101, 151-153, 248-269, 744-752, 3157-3440, 3826-3860, 4068-4157, and the open-ended **"4400+"**
    (S3 `business_append` starts at `app.rs:4398`).

  Where K meets it:
  - **app.rs 7227, 7324** (K2 test lines) fall inside "4400+" as written. They're in `mod tests` (from
    `:6986`), not in `business_append`, but the range is open-ended, so treat them as overlapping. K3's
    4195-4201 is below 4398 and disjoint.
  - **mcp.rs 2310, 2379** (K2 test lines) vs S3/S6.
  - **main.rs mod list** (K1 `mod scrub;`) vs S1 `mod brain_dedupe;`: different lines, but adjacent hunks can
    conflict.
  - config.rs 451-457 (K3) vs S4's settings struct; brain.rs 669-678 (K3) vs 15-17 / 800-822; web.rs 206-275
    (K2) vs 152 / 805-806. All disjoint.
  - Brain v2 doesn't edit vault.rs, and its `vault::redact` calls keep their behaviour through the delegate.

  **Merge order and the merge-up rule** (the same rule for SW2):
  1. main stays FF-only; one merge at a time; no rebase in the shared tree.
  2. **K1** can merge whenever it's ready: it has no line shared with Brain v2 beyond the mod list.
  3. **K2** prefers to merge **before Brain v2 S3 branches**. S3 and **S6** are the slices that edit mcp.rs and
     app.rs (S3 also "4400+"). If S3 has branched by then, K2 waits until S3 has merged. The same holds for S6
     (rev-3 LOW). K2 never merges while S3 or S6 is building on an older main without the step-5 merge-up.
  4. **K3** may merge any time after K1 (its lines are disjoint from every Brain v2 slice).
  5. Whichever branch merges **second** on a shared file:
     - merges current main into its own branch, in its own worktree (a merge commit, no rebase);
     - **re-quotes every range in its plan row** against the new main, with old → new line numbers in its
       handoff;
     - re-runs the full test suite and its mutation list;
     - gets a **diff-only re-review of the merge commit** before main fast-forwards.
  6. Message the Brain v2 thread before K2 merges, and the SW2 thread before K2 and K4 merge.
- **Held:** runner.rs kill_tree (#4) isn't touched.

## 8. ETA and cost (re-quoted, review M7)

| Gate | Likely | Worst |
|---|---|---|
| Diff-only plan re-review + fixes | 1–2 h | 4 h |
| K1 build + review | 5 h | 9 h |
| K2 ∥ K3 build + reviews (the §2.2 goldens dominate) | 8–10 h | 16 h |
| K4 build + review (~40 writer rows, scan triage) | 4 h | 8 h |
| Re-reviews, live check, merge | 3–4 h | 8 h |
| **Total (wall, K2 ∥ K3)** | **2–3 days** | **4 days** |

Cost: 4 Opus builders, 4 Opus HIGH reviews, about 3–4 diff-only re-reviews and 1 plan re-review: about 12–14
Opus sessions. Peak is 2 worktrees (K2 ∥ K3), counted against the 6-thread limit.

## 9. Open risks and questions (defaults let building start)

1. **User-visible (L4), goes in the CHANGELOG:** with the union set, the window draft holds back at least 39
   chars (the MCP secret is 40), even with an empty vault. The saved text still arrives whole. Transcripts and
   live text show `[redacted]` for the API token and MCP secrets. Default: accept. These values are never
   meant to show.
2. Poisoned-scrubber marker: "text hidden: scrubber unavailable".
3. Not caught by any scan: a cut or shaping done into an intermediate variable before redact. This goes on the
   review checklist in `docs/review-log-app.md` "Recurring bug patterns".
4. `{s:.N}` with N ≤ 4 on a string isn't flagged (rule in §2.3).
5. `local-ai/server.log` isn't scrubbed (row #18). Revisit if the local server ever logs prompts.
6. If K3's legacy audit finds free text bypassing redaction, it's filed as a follow-up task.
7. Task files written before K4b aren't rewritten: a vault value saved in clear in an old `tasks/task-N.md`
   (or a subtask file) stays there until that task is next saved, which redacts every field (K4b). Also, when
   the vault set is unavailable, `redact` hides the whole field, so a save then stores the hidden marker.
8. `code_lines` takes a `#[cfg(test)]` item as one line when its braces balance; a one-line test item with an
   unbalanced `{`/`}` inside a string literal would hide code up to the next `}` at its indent. None exist.

## 10. Review findings → fixes

| Finding | Where fixed |
|---|---|
| H1 `tx` pub; scan can't match | §2.2 private `tx` + `subscribe()`; §2.3 `hub_tx_is_private`, `sse_and_ws_sites_exact` (11 exact lines); M13, M14 |
| H2 flush semantics | §2.2 table (draft_reset, saved text, turn_end, no-turn delta, lag, new turn); unchanged signatures; M15, M16 |
| M1 app.rs lines, drop extras, ≥16 | §2.1, §3 K1 (544-546, 2620-2622, 2636); M17 |
| M2 global state | §2.1 injectable `Secrets`; `Hub::with_secrets` |
| M3 missing sinks / idioms | §1 rows 10, 17-20; §2.3 `text_writers_go_through_scrub` patterns; M8 |
| M4 scan narrowing + shape-before-redact | §2.3 rules (precision ≥ 5 / `*` / `$`; char-chain only; counts); `shape_before_redact`; §9.3-4 |
| M5 missing mutations | §5 M8, M11-M16 |
| M6 legacy audit unbounded | §1 row 7; §3 bounded K3 audit, no layer |
| M7 ETA | §8 |
| L1 ranges | §3 K2 web.rs 206-275, v1_events 239, 270-312 |
| L2 `log_append` Result + per line | §2.1 `append_text` (returns `Result`; task writers redact each line before `one_line`) |
| L3 split test | §4 K2 `secret_split_never_on_bus` cases |
| L4 hold lag + union scope | §2.1 delegates vault-only; §9.1 CHANGELOG |
| L5 merge before B0; A5 shift | §7 |
| L6 live check token | §6 |
| **Rev-2 re-review** | |
| N1 (HIGH) generation bumped in the wrong place; redaction before `Vault::load` | §2.1 "Generation": bump inside `refresh_values` (`vault.rs:222-246`) under the write lock, read the gen before `VALUES`; covers `app.rs:546` and `main.rs:1022`; §3 K1 range `:222-246`, no mutator edits; §4 `snapshot_before_load_then_load_redacts`, `mutator_refresh_bumps_generation`; §5 M18 |
| N2 (MED) flush must pass the gap rule; v1 goldens on the union set | §2.2 turn_end row (W and V: tracked and `n == last+1`, else drop); "Byte-identical" paragraph (v1 union, /ws vault-only); §4 gap-rule flush goldens (joined mid-turn, lag, gap, evicted, grant lost); §5 M20 |
| N3 (MED) test-site count; mcp.rs and app.rs test lines; Brain v2 merge order | §2.2 full list (3 production + 25 test lines in 12 files + 3 in `ws_tests` = 13 test files); §3 K2 row; §7 mcp.rs correction (the SW2 line 741 change), Brain v2 overlap list and the 6-step merge-up rule |
| N4 (MED) `set_extra("token")` namespace; duplicate of `App.mcp_secrets` | §2.1 typed `Secrets` (immutable `api_token`, separate MCP map), `App.mcp_secrets` removed (one source); §3 K1 app.rs 451/579/2620-2645; §2.3 `one_mcp_secret_store`; §4 `thread_named_token_keeps_api_token`; §5 M21 |
| L-a writer formats | §2.1 `append_text` (redact the caller's exact bytes) + the 6-writer table (fake log tabs, ledger `needs_newline` + trailing `\n` + `row.ledgered`, Brain symlink check at the caller); §4 `append_text_writers_golden` |
| L-b missing mutations | §5 M19 (W forwards a dropped part's flush), M14b (new `Message::Text` site) |
| L-c tracker bounds | §2.2 "Bounds" (fixed-size entries, cleared at flush, `turn_ended`, new turn and lag, LRU 64); §4 `trackers_bounded`; §5 M22 |
| **Rev-3 re-review (PASS-WITH-NITS)** | |
| LOW `mcp_gen` ordering | §2.1 "`mcp_gen` ordering": bump after the store, inside the Mutex; gen read before the map; §4 `mcp_gen_after_store` |
| LOW `v1_secret_max_len` dead after K2 | §2.1: K2 deletes it, doesn't migrate it |
| LOW `WsDraft` lacks the current part | §2.2 Bounds: `part` field; `dropped_upto = part` at `draft_reset` and saved text |
| LOW SW2 plan text, and S6 in step 3 | §7: SW2 l.775 ("K doesn't edit mcp.rs") and its A3 row l.758 ("disjoint") must say K2 edits `mcp.rs:2310, 2379` and merges serially with A3; step 3 now names S6 too. Handoff to the SW2 planner stays open |
| Nit: gen-0 assumption in a shared test binary | §4: assert on a unique secret |
| Nit: ledger `create(true)` | §2.1 ledger row note |

### K1 deviations (approved by the orchestrator, 2026-12-12)

1. **`append_text` lands in K3, not K1.** In K1 it has no production caller, so it would be dead code and fail
   `clippy -D warnings` (no `#[allow]`). K3 adds it together with its 6 callers. K1 still adds
   `append_text_writers_golden` (in `src/scrub/tests.rs`), which pins today's bytes of the 6 writers; K3 must
   keep it green unchanged.
2. **`Hub::with_secrets`, `Hub::secrets()` and the two redact calls in `emit`/`broadcast` land in K1**
   (`events.rs` Hub struct, `new`, `emit`, `broadcast`: K2's ranges). K1's tests need them
   (`thread_named_token_keeps_api_token` on the bus, `snapshot_before_load_then_load_redacts` through a Hub).
   `Hub::new` is now `#[cfg(test)]` and uses `Secrets::global_vault_only()`. So from K1 on, transcripts and
   bus lines also redact the API token and live MCP secrets (`[redacted]`). `tx` privacy, `subscribe()` and the
   producer sink stay in K2.
3. Small consequences, all K1: the cut-scan allowlist (`vault.rs` `cut_scan_tests`, K4's range) re-points 6
   entries to `scrub.rs` (clip, StreamScrub, the MCP secret generator moved there), and
   `redact_clip_cuts_after_redacting_at_every_point` moved to `scrub/tests.rs` as
   `clip_cuts_after_redacting_at_every_point`. `mutator_refresh_bumps_generation` lives in
   `app/app_keys_tests.rs` (the only place a test `KeyWriter` can be built). `Cut`/`Shape` moved to `scrub.rs`
   and are re-exported from `vault`. `SCRUB_TURNS_MAX` is re-exported from `events` under `cfg(test)` only
   (its one user is `web/ws_tests.rs`).

### K2 deviations (approved by the orchestrator, 2026-12-12)

1. **Three v1 unit tests rewritten onto the real path.** `a_secret_split_across_deltas_is_redacted`,
   `after_a_lag_open_turns_send_nothing_more` and `deltas_carry_their_part_and_n_keeps_rising` (api/v1_events.rs
   tests) called `DeltaScrub::push/flush`, which no longer redacts (it became `scrub::GapTrack`). They now drive
   `hub.translate`/`turn_end` → bus → `v1_line` with the same expected texts and asserts. The builder notes map
   each old call to its new path.
2. **`Hub::broadcast` refuses `kind: "delta"`.** Only the stream sink (a private `Hub::send`) puts deltas on the
   bus. Production had no other sender (grep: only `events.rs` `translate` and `turn_end`). Two
   `api/v1_stream_tests.rs` tests (`the_turn_cap_evicts_the_oldest_and_fails_closed`,
   `a_turn_joined_midway_or_with_a_gap_sends_nothing_more`) used a helper that broadcast raw deltas; they now drive
   the producer (one known thread per turn; joined = stream opened after n = 1; gap = the stream lagged), same
   asserts. The helper is deleted.
3. **`translate` stores part 1 at a turn's first delta** (was `part.max(1)` without storing). A turn whose first
   delta came before any `message_start` then moves to part 2 at the next `message_start`, so the producer's held
   tail becomes context (never sent), and /ws's part-based mark works. /ws frames for that sequence are
   byte-identical except the new message's `part` value (2, was 1; `ui/` never reads `part`), pinned by
   `ws_golden_delta_first_then_new_message`. **v1 differs for that one sequence**: the new message is part 2,
   and the old message's held tail isn't sent in it (at 2680a21: part 1, tail glued to the new text). Pinned by
   `v1_delta_first_then_new_message_is_part_2`. A CLI sequence that starts with `message_start` (every real one)
   is unchanged on both feeds.
4. `GapTrack` is one type for both consumers (the plan's `WsDraft` and `GapTrack`), to avoid duplicate tracker
   code. `ws_lines` no longer takes `&App`; the pump logs its notes. `v1_line` is the v1 stream's per-line step,
   moved out of the stream loop so it can be tested; the loop's order is kept (an unverified client gets only
   `client_revoked`, and nothing is tracked).
5. The review-scrub-k1 LOWs, folded in: the whole set is sorted longest-first (vault, token and MCP secrets
   together; `vault_value_inside_the_token_is_redacted_whole`); `mcp_gen_after_store` has a drop guard; the
   `TurnScrub` alias and the `events::SCRUB_TURNS_MAX` re-export are gone.

### K2 review fixes (review-scrub-k2, 2026-12-12)

- **Withdrawn: the claim that `frame()`'s `v1_scrub` (`api/v1_events.rs`) is dead after K2.** It is egress
  redaction: a line sits in the bus queue already scrubbed with the set of the moment it was sent, so a value
  added to the vault before it is framed is caught only there. Kept, and pinned by
  `frame_redacts_a_secret_added_while_the_line_was_queued` (fails with `v1_scrub` removed from `frame`).
- `StreamScrub::push`, `draft_reset`, `lagged` and `vault::max_len` had only test callers after K2: deleted. Their
  tests use `push_part` and `Secrets::max_len`; the 2680a21 goldens emulate the old consumer's `draft_reset` and
  `lagged` in test-local helpers.
- `turn_end`'s re-scrub of the held text is pinned by
  `turn_end_rescrubs_held_text_for_a_secret_added_after_the_last_delta` (a late vault value split across a
  `message_start`; `send` alone sees only its second half).

### K3 notes (builder, 2026-12-12)

1. **M7 doesn't reach the task logs, so they get M7b.** The task writers redact each line before
   `one_line`, so removing the redact inside `append_text` leaves them clean. M7b (remove the per-line
   redact in `tasks.rs`) fails `task_log_redacts_each_line`, which uses a secret holding two spaces: once
   `one_line` joins them it no longer matches, so `append_text`'s redact alone would leak it.
2. **The fake notify log writer is `notify::fake_log(path, ..)`.** `fake` still finds the path in
   `FAKE_LOG`. The split lets `fake_notify_log_via_scrub` write to its own file without racing
   `append_text_writers_golden` over the process-global path.
3. **`append_text` keeps a trailing newline when the scrubber is unavailable** (it writes `HIDDEN\n`), so
   a log stays one entry per line.
4. **Legacy audit:** `docs/scrub-legacy-audit.md`. No vault value in any reply (no STOP item). 5 gaps are
   filed as follow-ups there. `legacy_guard_loopback_and_token` is new (no guard test existed).

### K4 notes (builder, 2026-12-12)

1. **K4 is split.** K4a (`src/scrub/guard_tests.rs`): `hub_tx_is_private`, `sse_and_ws_sites_exact` (11
   sites, now `v1_events.rs:185, 187, 252, 281` and `web.rs:264, 272, 687, 689, 696, 871, 880`),
   `one_mcp_secret_store`, `audit_append_callers`, plus `audit_line_redacts` (named in M12, didn't exist).
   Each scan has a planted-violation self-test. K4b: the cut scan move with its new rules,
   `text_writers_go_through_scrub` and `shape_before_redact`.
2. Until K4b moves the cut scan, K4a reuses its `rs_files` and `code_lines` (made `pub(crate)` in
   `vault.rs`'s `cut_scan_tests`), so no second copy of the line reader exists.
3. `audit_append_callers` names the enclosing fn by its `fn NAME(` line, including the call's own line, so a
   one-line fn counts as its own caller. A `redact(` after the call doesn't count.
4. Review k4a fixes: `sse_and_ws_sites_exact` counts copies per (file, line) (a pasted 2nd copy of a listed
   line is new), and in a file naming `WebSocket` every `.send(`/`.feed(`/`send_all(`/`.start_send(` and any
   `Message::` is a site (so `socket.send(raw.into())` and `Message::from` are caught; the `/ws` Close match
   arm is listed). `audit_append_callers` flags every mention of `audit_append` outside its queue.rs
   definition (aliases, re-exports, fn pointers).
5. **K4b** (`src/scrub/cut_scan_tests.rs`, `src/scrub/guard_tests.rs`): the cut scan moved out of `vault.rs`
   (`vault.rs` keeps the snippet/slug behavior test as `snippet_cut_tests`), with its line reader. New rules:
   cutting precisions (`.*`, `.name$`, `.N$`, N >= 5; only inside a `{arg:spec}` with no spaces, quotes or
   commas, so struct literals like `{ release: "0.7.1" }` don't count) and skip/take on a char chain (2 new
   rows, as expected). All 92 cut rows and the 69 `text_writers_go_through_scrub` rows are exact trimmed lines,
   counted per copy (`unlisted_and_stale`). `shape_before_redact`: 0 hits. `code_lines` fix (review LOW,
   vault.rs:730): a one-line `#[cfg(test)]` item (next line or same line, also an enum variant or match arm)
   hides only itself. WebSocket send scan also triggers on `ws::Message` / `extract::ws` (review k4a LOW).
   tasks.rs: every Task/SubtaskFile text field is redacted before it is flattened (`clean_line`), and so is
   `update`'s status log line.
