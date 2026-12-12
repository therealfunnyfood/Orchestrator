# Plan: shared workspaces v2 (task-22), clean-sheet rebuild

Status: PLAN ONLY, **rev 5.1**, 2026-12-12 (rev 1 → FIX-REQUIRED `review-plan-sw2`; rev 2 → FIX-REQUIRED
`rereview-plan-sw2`, 4 MED + 1 LOW; rev 3 → FIX-REQUIRED `rereview2-plan-sw2`, 2 MED + 3 LOW + 1 NIT; rev 4 →
FIX-REQUIRED `rereview3-plan-sw2`, 2 MED + 2 LOW; all in
`docs/review-log-sw2.md`; every finding folded in, see §0). Scrub plan input: rev 3.1, commit e437d82 on branch
`scrub-k`. Base: main 2680a21 (0.8.4). Nothing built. Line numbers are at 2680a21; builders
re-find them by function name after the predecessors merge: Brain v2 (branch `lessons-brain`, plan
`docs/plan-brain-v2.md`, keyed here on its **slice names S1–S5**, read at 57dbb2a; it is still being amended, so
slice names, not commits or ranges, are the contract), the scrub sink (`docs/plan-scrub-sink.md`, parts **K1–K4**)
and the kill fix (thread `killfix`, `docs/plan-killfix.md` on branch `killfix`, **part A**).
Inputs: `docs/sw2/harvest.md` (R1–R51, old design, what went wrong, reuse list), `docs/sw2/foundation-audit.md`,
`docs/rewrite-candidates.md` items 1, 3, 5, 6, `docs/plan-direct-phone.md` (task-21), playbook §5.
User rules folded in: 12-12 01:09 ("remake it from the beginning … best quality"), 01:16 (look-around, plan, robust
build), 01:20 ("if rewriting a feature is the best way … never be afraid to do that", foundation pieces included).

## TL;DR

- **What ships:** a host shares ONE workspace with a guest's own Orchestrator over an encrypted peer-to-peer link
  (iroh/QUIC, public relays carry ciphertext only, self-hosted relay setting). The guest chats, runs and stops threads,
  answers plain questions, sees the workspace's Needs-you and pipelines, sees usage % and reset times only. The host
  pairs with a 6-digit code on both screens, pauses, revokes (optionally stopping the guest's threads) and sets the
  guest-approve switch and Trusted guest in the native Allow. Nothing else of the host's ever crosses.
- **How it's different from 0.9.0:** (1) **foundation first**: four foundation rewrites (workspace identity,
  MCP tool table, event bus on the separate scrub-sink plan's one output scrubber, session policy) land before any share code; (2) **vertical
  slices**: each user path is UI + IPC/route + handler + tests in ONE slice, wired to a generated contract fixture
  from day 1; no hand-written fake replies anywhere; (3) **allowlists only**: tools, routes, IPC ops, event
  fields, files and approvals are fail-closed tables with exhaustive "every item classified" tests; (4) **one state
  machine** for the link and one close path for revoke; (5) **scope cut**: no command list (7 review rounds last
  time).
- **Remote-peer layer** (`src/remote/`) = frames, session, v1 dispatch, link state machine, carriers. Sharing adds
  the iroh carrier; task-21 later adds a TLS/WebSocket carrier and reuses everything else.
- **Size:** 17 slices (+1 optional), 4 waves, 3–4 parallel worktrees at most. **Predecessors (other plans):**
  Brain v2 S1–S5, scrub sink K1–K4, kill fix part A.
- **ETA to "ready, say release"** (rev 2, re-review from ~02:30 12-12): best 12-14 14:00, **likely 12-15 23:30,
  worst 12-18 00:00**. The scrub sink K1–K4 (likely 2–3 days, worst 4) must merge before B0/A4/A5 and is now the
  critical path; A3 (8–12 h) waits on Brain v2 S3; reviews costed at ~2× rev 1.
- **Cost:** best ≈ $450, **likely ≈ $610, worst ≈ $840** (no new money; tokens only; K1–K4, Brain v2 and the kill
  fix are costed in their own plans). This is a lot: see §10 for a leaner cut (−$80–110) and the stop-and-ask triggers.
- **11 open questions** (§11), each with a default so building can start on the defaults.

---

## 0. Rev 2: plan-review findings and where each is folded in

| Finding (review-plan-sw2) | Fix | Where |
|---|---|---|
| **H1** guest signed intents became `By::Client(Intent)` = "the user"; `is_user()` doesn't exist | Auth maps a verified client of kind `guest` to `By::Peer(PeerProof)`, never `By::Client`; the signed `client_id` must be the client of the member pinned to the carrier's node id; guest gating keys on **client kind**, not `Transport::Peer` (task-21's `phone-direct` clients ride the same transport as `By::Client`) | §2.3, §2.6 step 1, I9, I15, B2, V2 |
| **H2** `sub{ws}` skipped gateway steps 2-5; ws stamping alone leaks host-only Needs per-entry events (`needs_app.rs:932-960`) and `client_enrolled` (`v1_events.rs:61`) | `sub` is a normal GUEST route row (`GET /v1/workspaces/{ws}/events`) through every gateway step; a fail-closed **guest event allowlist** (`GUEST_EVENTS`, kind + field rule; Needs events pass only with `audience == Workspace`) with an exhaustive "every event kind classified" test | §2.3, §2.6, I6, I10, A4, V2 |
| **H3** CLI-loaded context (resumed pre-share sessions/transcripts, auto-memory, user/ancestor CLAUDE.md) bypasses hook + MCP table | Shared sessions start fresh at share start (no `--resume` across the share epoch), a read floor at `shared_at` on every transcript path, auto-memory forced off, user/ancestor CLAUDE.md shut off by a documented CLI mechanism confirmed in a B1 probe (missing → share creation stays refused + stop and ask), hook read-deny on the CLI's config/projects dirs; fake-CLI arg/env tests + one real-CLI canary (Q11) | §2.7, I16, B1, D2b |
| MED Brain v2 coordination stale vs 57dbb2a | Re-keyed on slice names: A3 after S3; A5 after S1+S3 (D11 `brain_policy`); B1 after S4 (`runner.rs ~495-515`); V1 after S2 (`routes.rs 286`, `main.rs 132`); B0 does D2's `ws_key` → WorkspaceId rename | §1.2, §4, §6 |
| MED ETA/cost optimistic | A3 at 8–12 h on the critical path behind Brain v2 S3; reviews ~2×; stop trigger moves with the new likely | §10 |
| MED guest stop reaches held `kill_tree` | Every guest-reachable stop (V3 stop row, V4 revoke+stop, MCP `stop_thread` in shared sessions) lands only after kill fix part A merges; until then those rows/tools are absent (fail closed) | §1.1 W15, A3, V3, V4, §6, Q8 |
| MED S0 strict flag already default; SHARE_OPS hidden from `main_ops()` | S0's mutation replaced: `main_ops()` unions `SHARE_OPS`; unknown `share_*` op refused | S0 |
| MED origin not propagated to spawned threads | `Origin::Agent{key, cause}`: a turn's cause is inherited by threads it spawns and messages it sends; revoke+stop, approvals and usage key on cause | §2.5, I17, B2, V4, V5, V6 |
| MED pre-auth caps, host IP disclosure, ALPN refusal, share-root sanity | Pre-auth caps (I18); L8 accepted limit + UI text; versionless ALPN + in-band version → `refused{update_needed}`; share-root sanity (I19) | §2.1, §2.3, §2.4, P1, P2, V1 |
| LOW D2 relay `none` only | P2 relay-path test + D2 row through a local dev relay | P2, D2 |
| LOW Q1 vs Q6 contradict on V7 | One rule: V7 optional, ships only if merged before D1 | §11 Q1, Q6 |
| LOW R3 cites Q2 | → Q3 | §1.3 |
| LOW review log name | `docs/review-log-sw2.md` everywhere | §3, §6 |
| LOW harvest Q10/Q11 kept unasked | Asked as Q9/Q10 with defaults | §11 |
| LOW who decides the join card | Window only; phone sees it read-only | §2.4, V1 |
| LOW `dismiss_need` not limited to workspace cards | Shared sessions may dismiss only `audience == Workspace` entries of their ws | A3, I10 |
| Reviewer: add 2 questions (pre-share history; guest stop while kill fix held) | Q7, Q8 | §11 |
| **Scrub-sink amendment** (+ scrub plan rev 2 input) | K1–K4 merge before **B0** (so before A4 and A5); A4 shrinks to what K doesn't cover: the ws scope stamp, `subscribe_all` (K's private-`tx` `subscribe()` renamed) + `subscribe_ws`, the `Guest` profile on K's `scrub.rs`, `GUEST_EVENTS`; A4's ranges re-found after K; A5's vault.rs range re-quoted after K; K's app.rs lines (rev 3: 451, 544-546, 579, 2620-2622, 2631-2645, 4195-4201, tests 7227, 7324) noted against A1/B1; K is on the critical path (likely 2–3 days, worst 4) | §1.1 W3/W4, I7, B0, A4, A5, §6, §10 |

**Rev 3 (rereview-plan-sw2: 4 MED, 1 LOW):**

| Finding | Fix | Where |
|---|---|---|
| M1 H1 half propagated: "`Transport::Peer` refuses non-GUEST rows" still gates on the transport | The GUEST-column check keys on the client kind (any transport); on a peer link P1 refuses only the pairing and preview special routes (web.rs, `/mcp` and the token stack are unreachable from a carrier by construction). A `phone-direct` client over the mem carrier passes non-GUEST rows | §2.3, I4, I15, P1, V2 |
| M2 a turn running at share start keeps its private policy and pre-share context, and its post-`shared_at` events pass the floor | Share creation refuses while any work is queued or running in that workspace, checked under the `queues` lock that also guards worker start, in the same critical section that sets `shared_at` | §2.7, I16, V1 |
| M3 the shared folder's CLAUDE.md / CLAUDE.local.md / `.claude` rules and their `@` imports pull outside files into context | Write-deny `CLAUDE.md` and `CLAUDE.local.md` at any depth (`.claude/**` is already a dot name) in shared sessions, AND an import scan at share creation and at every shared session start: any import that resolves outside the root, or can't be resolved, refuses the session (fail closed); test + D2b canary row | §2.7, I20, A2, B1, V1, D2b |
| M4 K edits mcp.rs (test sites `mcp.rs:2310, 2379`) | §6 no longer says K skips mcp.rs. Collision check against the exact K ranges of scrub plan rev 3 (§6 "Scrub sink coordination"): no range collision with any SW2 slice; A3's mcp.rs ranges end at 1611 and the K2 lines sit in the test module (from 1781). Rule: A3 leaves mcp.rs's test module in place; A3 and K2 merge serially, and whichever merges second merges main first, re-points the two lines if needed and gets a diff-only re-review. A4's rename list names all 28 K2 sites incl. `mcp.rs:2310, 2379` and `app.rs:7227, 7324` (wherever A3 left them). K1 removes `App.mcp_secrets` and makes the API token a fixed constructor field: A4's Guest profile uses K's `Secrets` | §1.1 W3, A3, A4, §6 |
| LOW `Hub::subscribe(Scope::Ws)` vs `subscribe_ws(&WorkspaceId)` | One API: `subscribe_all()` and `subscribe_ws(&WorkspaceId)`; no `Scope` enum | §1.1 W3, I6, §2.3 |

**Rev 4 (rereview2-plan-sw2: 2 MED, 3 LOW, 1 NIT; plus scrub plan rev 3.1):**

| Finding | Fix | Where |
|---|---|---|
| M1' window between V1 and V2: a paired guest reaches every non-pairing/preview v1 row | **B2** lands the `guest: Option<GuestRule>` column on every ROUTES row, all `None`, plus the client-kind check in `dispatch`: a `guest` client reaches **no** row until a slice opens one (fail closed). V1 merges after B2, so no member exists before the block does; V2–V6 only fill rows | §2.3, I4, P1, B2, V2 |
| M3' files imported by the folder's CLAUDE.md stay writable, so an outside import can be added mid-session | The import scan returns its **closure** (every in-root file it reached, canonical); `SessionPolicy` carries it into the hook's per-session policy file and the hook write-denies every file in it, not just the two names; the B1 probe records whether the CLI re-resolves imports mid-session | §2.7, I20, B1, D2b row (6) |
| LOW §6 / §10 / Q11 said the canary runs "right after B1" | All say "after B1 and V1", like D2b | §6, §10, §11 Q11 |
| LOW "Loopback refuses guest client ids" was an unowned transport rule | Resolved as part of the kind rule: a `guest` client is valid only with a `PeerCtx` whose pinned node matches its member (I15). Loopback has no `PeerCtx`, so a guest signature there is refused (401). Owner B2, test `guest_kind_without_peer_ctx_refused`; V2's exhaustive test runs over the mem carrier only | §2.3, I15, B2, V2 |
| LOW pre-share work held outside `App.queues` (orchestrator inbox, scheduled resumes) enters after `shared_at` | Share creation also refuses while any thread of the workspace has inbox items or a scheduled resume, checked in the same critical section (lock order `queues → workers → inbox → resumes → share registry`); inbound cross-workspace messages into a shared workspace are refused (inbox insert checks exposure under the inbox lock) | §2.7, I16, V1 |
| NIT W3 called `clients_app.rs:1053` a production subscriber | 3 production subscribers; `clients_app.rs:1053` is test code | §1.1 W3 |
| Scrub plan rev 3.1 (e437d82, `scrub-k`) asks: fix "K doesn't edit mcp.rs" (its l.775) and the A3 row (its l.758) | Already rewritten in rev 3 and checked again against rev 3.1: §6 "Scrub sink coordination" and the §6 A3 row say K2 edits `mcp.rs:2310, 2379` (two test lines) and that K2 and A3 merge one after the other (whichever is second merges main first + diff-only re-review); the A3 slice note says the same. References now cite rev 3.1 | §4 A3, §6 |

**Rev 5 (rereview3-plan-sw2: 2 MED, 2 LOW). Rule used: one entry point, one source check, fail closed.**

| Finding | Fix | Where |
|---|---|---|
| M-a intents leave v1.rs at 331-343 for `v1_intents::handle` before auth and the inner `dispatch` (v1.rs:408); `By::Client` is built at v1_intents.rs:135/139 and v1.rs:107-108 | A single **guest gate** is the first statement of P1's `dispatch(ctx, req)` (everything after `gate_http`), **before the intent branch**, so every request kind passes it. It reads the claimed client from either header. **Guests may not use Orch-Intent at all** (intents are the user's own, §1.6): a guest-kind client with an intent → 401, and every GUEST rule is Orch-Sig only. On a guest member's link, a request whose claimed client isn't that member's → 401; a guest client without a matching `PeerCtx` → 401; otherwise the GUEST column decides. Backstop: `v1_intents` `consume`/`consume_chat` and v1.rs:107-108 refuse a guest-kind client. B2 lists `api/v1.rs` and `api/v1_intents.rs`; its all-routes test runs every row with Orch-Sig AND Orch-Intent | §2.3, §2.6, I4, I15, B2 |
| M-b the cross-workspace block targeted the inbox, but other workspaces and Command deliver straight into the thread queue (`xws_put` → `deliver`, xws_app.rs:397-401; Command via `xws_put`, command_app.rs:192) | **Refuse by source in `xws_put`**, the one function both use: target workspace shared and source ≠ that workspace (another workspace, or Command) → refused with a reason to the sender, for thread and orchestrator targets alike. Same-workspace `message_orchestrator` (`post_news`, app.rs:1880; B2 relies on it) and usage-limit resumes (`schedule_resume`) are work of the shared workspace itself and **keep working unchanged**. The rev 4 "inbox insert re-checks exposure" rule is removed | §2.7, I16, V1 |
| LOW `App.notices` (app.rs:428) also holds pre-share text | Added to the refuse-while-pending check in the same critical section; lock order `queues → workers → inbox → resumes → notices → share registry` | §2.7, I16, V1 |
| LOW `policy/hook.rs` (A2's file) enforces the closure deny but B1 didn't list it | **B1** teaches the hook to read the closure from the per-session policy file; `src/policy/hook.rs` added to B1's files. Merge order already fits (B1 after A2) | B1, §6 |
| rev 5 re-review (PASS-WITH-NITS, 4 LOW + 1 NIT; **rev 5.1**, text only) | (1) Command's second path `cmd_draft_user` allowed on purpose (user-reviewed text), tested; V1 adds `src/app/command_app.rs`, `xws_put` returns a `Result`, refusal before the approval card; (2) source check named at `deliver`/`enqueue` and `post_news` + race test; (3) B2 gate-only-on-Orch-Sig mutation tied to `guest_intent_refused_at_entry` (asserts the entry code); (4) I15 backstop worded as "never `By::Client`"; (5) refuse-while-pending message says how to clear notices | §2.7, I15, B2, V1 |

### P2 deviations (2026-12-12, orchestrator decision)

| Deviation | Why | Owner |
|---|---|---|
| P2 keeps `mod remote` (main.rs), `Transport::Peer` + its `is_peer` arm (api/mod.rs), `App::link_node_key` (app/app_keys.rs) and `AppKey::PeerNode` (vault.rs) `#[cfg(test)]`, each marked `// V1 removes this cfg(test)`; the acceptor/endpoint lifecycle (`remote::endpoint::Link`) is built and tested but not started by the app | Removing the cfg in P2 makes P1's dialer side (linksm, `endpoint::dial`, `IrohCarrier::opened`, `NodeStatus` variants, `PeerCtx` reads) non-test with no consumer until V1/B2: 17 dead_code warnings, and `#[allow]` is banned | **V1**: removes every marker together, starts `endpoint::Link` in main.rs (app `Directory`, the "needed" predicate, `link_node_key` for the key, the relay setting → `BindCfg.relay`), makes `mem` `#[cfg(test)] pub mod mem`, deletes the tripwire test `remote::iroh_tests::v1_owns_the_cfg_test_removal` |
| Size gate measured with the cfg removed and the lifecycle wired in an uncommitted scratch change (reverted byte-identical) | iroh isn't linked into the release exe while `mod remote` is test-only | measured: 19,461,632 → 29,948,416 bytes, **+10.49 MB** (gate 15 MB) |

## 1. Look-around (every mechanism the feature touches)

Verdicts: **REWRITE** (one line why), **HARDEN**, **FOLD** (used as is, with a new rule), **EXCLUDE** (with reason).

### 1.1 Rewrite-vs-harden decisions (user rule 01:20; rewrite-candidates 1, 3, 5, 6)

| # | Piece | Where (2680a21) | Verdict | One line of reasoning |
|---|---|---|---|---|
| W1 | Workspace identity | `app.rs:368-372` (FNV-32 `orch_key`), `store.rs:446-470` (`same_path`, `ProjectNotes`) | **REWRITE** → `src/workspaces.rs`: `WorkspaceId` (random 128-bit, `w_` + 26 Crockford), canonical path, registry id↔path | A collision-prone hash of a path that leaks the user's folder layout can't be patched into a stable, private identity; a typed id removes the class. `orch_key` stays only as the legacy v1 alias for already-paired phones (207 uses; no isolation gain in rewriting them). |
| W2 | Session-key → workspace lookup | `app.rs:622-635` `ws_of` (fallback to the window's workspace) + `ws_of_known` (duplicate) | **REWRITE**: one `App::ws(key) -> Option<Workspace>`, both old functions deleted, 65 + 9 call sites converted (compiler-guided) | A fallback that silently acts on whatever workspace is visible is a confused deputy for local callers too; a third `ws_of_*` would be the patch. |
| W3 | Event bus | `events.rs:16-19, 109-178, 262-291`; 3 production subscribers (`web.rs:255, 668`, `v1_events.rs:239`; `clients_app.rs:1053` is a test) | **REWRITE**: typed `HubEvent { ws: Option<WorkspaceId>, thread, line }`, `Hub::subscribe_all()` (the window, business feed, loopback v1) and `Hub::subscribe_ws(&WorkspaceId)` (stamped events only), workspace stamped once at `emit`; built in A4 **on top of K2's producer-side sink** (ranges re-found after K), plus the guest event allowlist (H2) | Filtering per consumer is where leaks happen; scoping at the source makes "no workspace id = never delivered remotely" structural. |
| W4 | Output scrubbing (rewrite-candidates #5) | `vault.rs:45` `redact`, `:95-134` clip helpers; per-chunk bus redaction `events.rs:178` | **HARDEN into one sink — owned by the scrub-sink plan (K1–K4, `docs/plan-scrub-sink.md`)**: `src/scrub.rs` `SecretSet`, producer-side `StreamScrub` in the Hub, redact-then-cut, source scans. **This plan adds only the `Guest` profile** on K's `scrub.rs` (A4) | The bug class is N output paths each redacting differently; K fixes it for every consumer. The guest egress (old `egress.rs`) becomes one profile on top, so it's built once. |
| W5 | MCP dispatcher + tool lists (rewrite-candidates #3) | `mcp.rs:15-221` `ui_tools`, `:249-293` `BATCHABLE`/`NEVER_BATCH`/`MCP_TOOL_ALLOWLIST`, `:575-819` `thread_tools`, `:964-1544` `call()` match, `:1544-1611` `may_call`/`session_tools`/`batch_one` | **REWRITE** → `src/mcp_tools.rs`: one `TOOLS: &[ToolSpec { name, schema, audience, exposure, batch, handler }]`; tools/list, may_call and batch derived from it | Five hand-kept lists that must agree is exactly how the 0.9.0 removal list leaked twice; one table + an exhaustive test makes "unclassified" unreachable. Done FIRST (patch-audit input: the guest allowlist builds on it). |
| W6 | Permission default (rewrite-candidates #6) | `runner.rs:382` (empty → `bypassPermissions`), `app.rs:2798-2800` `permission_for` | **REWRITE as part of `SessionPolicy`** (W7): no implicit default; the effective mode is an explicit per-workspace value (migration writes today's effective value, so private workspaces behave the same); shared → forced `default` + `approve` | An implicit default is how a shared workspace would silently run bypassed. |
| W6 build note (B1, 2026-12-12, agreed by the user via the orchestrator) | Deviation from the W6 row above | No per-workspace migration into `store.permissions`: it would freeze today's bypass into every existing workspace, so lowering "Default permission level for new projects" later would leave them bypassed. Built instead: the chain thread → workspace → saved `permission_default` is always explicit (`permission_default` written to settings.json on load if missing; empty or unknown → `manual`); the runner refuses an empty mode; shared sessions are forced to `manual`. store.rs gets only `session_epochs` | Tests `no_implicit_bypass`, `migration_writes_explicit_mode`, `lowering_permission_default_lowers_unset_workspace`, `runner_refuses_empty_mode` |
| W7 | Session containment | local AI's app-owned settings (`runner.rs:20-75, 375-420, 530`; `app.rs:1600-1660, 2831-2860`), orchestrator/Command spec sites `app.rs:2154, 2579, 2761` | **REWRITE** → `src/policy/`: one `SessionPolicy` builder used by local turns AND shared workspaces (strictest of both wins) | Two parallel containment paths (local, shared) would drift; one builder is reviewed once. |
| W8 | Path rule, PreToolUse hook, safelist | park-090 `share/pathrule.rs` (525), `share/hook.rs` (242), `safelist.rs` (81) | **REUSE (port)** into `src/policy/` | The Windows alias handling is the hardest, best-reviewed code of 0.9.0 (PASS-WITH-NITS); rewriting would re-open solved holes. |
| W9 | Approvals routing | `app.rs:2899-2965` `approve`; `store.rs:38` `always_allow` | **REWRITE the routing** (`src/policy/approval.rs`: `route(entry) -> Approver`), port `answer.rs` (`guest_may_answer`, never-list) | Routing by stored provenance is new; the classifier is proven (PASS). |
| W10 | Link / connection lifecycle, revoke delivery | park-090 `share/mod.rs` (912), `app/share_guest_app.rs` (755) | **REWRITE** as `remote::linksm` (pure table) + one `Session::close` | 8 + 3 review rounds came from three close paths and an unspecified state machine. |
| W11 | Framing, invite/SAS, wire structs, envscan, fence | park-090 `frame.rs`, `invite.rs`, `wire.rs`, `envscan.rs`, `scope.rs` | **REUSE (port)** | Small, fuzzed, vector-tested, PASS. |
| W12 | Share UI | park-090 `ui/app.js` share parts (~750) | **REWRITE** as `ui/share/*.js`, driven by generated fixtures | A global guest flag locked local cards (IA F1); 26/47 paths were broken. |
| W13 | Lists binding (approve, Trusted, kinds, keys) | park-090 `lists.rs` (audit-line binding) | **REWRITE**: HMAC over the security fields with a DPAPI app key (`app_keys.rs`); mismatch loads OFF/empty + one heads-up | One function instead of "last matching audit line" parsing (a MED with no killing test last time). |
| W14 | Turn execution (rewrite-candidates #2) | `app.rs:1530-1837`, `2084-2285` | **EXCLUDE from this plan** | Not needed for isolation; provenance (B2) is a one-line hook in each. If #2 is scheduled, run it after B2 or plan jointly. |
| W15 | `kill_tree` (rewrite-candidates #4) | `runner.rs:656-665`, reached from `run_once` cancel `:780` | **EXCLUDE from edits; DEPEND on the kill fix** (thread `killfix`, `docs/plan-killfix.md` on branch `killfix`, part A: per-run Job Objects, `kill_tree(pid)` deleted) | A guest's stop / revoke+stop (and a guest-steered agent's `stop_thread`) would be a new remote trigger for the held `taskkill /T`. So every guest-reachable stop path lands only after part A merges; until then those GUEST rows and the shared `stop_thread` exposure don't exist (fail closed, Q8). No slice touches kill code. |

### 1.2 Every other mechanism touched

| Mechanism | Where | Verdict | Fold / reason |
|---|---|---|---|
| Brain 0.8.4 + Brain v2 (`lessons-brain`, plan `docs/plan-brain-v2.md`, read at 57dbb2a; keyed on slice names) | `brain.rs:84-108`, `brain_core.rs:19-312`, `brain_agent.rs`; Brain v2 S1 (brain_core rewrite, `conv_key`/`ws_key`, app.rs 599), S2 (`main.rs 132/242-258`, `routes.rs 286`, `web.rs 152`), S3 (`mcp.rs 692-712, ~1490-1506, 1057/1066, 1102-1104, 1577`, new `brain_policy.rs`, `brain_agent.rs 156-252`), S4 (`runner.rs ~495-515` session env, auto-memory D10), S5 (tidy/UI) | FOLD: A3 after S3; A5 after S1+S3; B1 after S4; V1 after S2; B0 does D2's `ws_key` rename | New visibility `Guest`; a shared workspace's prompts and brain tools see only its own vault + `guest` notes. A5 adds the exposure check inside D11's `brain_policy::visible` (one place, beside the tag filter). **D10 auto-memory:** Brain v2 may leave Claude Code's auto-memory on; a shared session forces it off (strictest wins, B1/H3). **D2:** `ws_key` is to be swapped for the stable workspace id with a one-time key rename (B0). |
| CLI-loaded context (H3) | `runner.rs:393` `--setting-sources`, `:420-423` `--resume`/`--resume-session-at`; Claude Code's own auto-memory, user CLAUDE.md, ancestor-folder CLAUDE.md, its session transcripts under its config dir | HARDEN (B1, I16) | None of it passes the hook or the MCP table; see §2.7. |
| Hub events that name host-only things (H2) | `needs_app.rs:932-960` per-entry announce, `v1_events.rs:61` `client_enrolled`, `client_revoked`, settings/plan events | FOLD (A4 `GUEST_EVENTS`, V2 wiring) | Fail-closed kind + field allowlist for guests; host-only by default. |
| Lessons (global/dev/business/project; task-23) | `store.rs:243-257`, Brain v2 D8/D11 | FOLD (A5) | Shared workspaces get no central lessons unless the host ticks "share lessons" per workspace (default off). `save_lessons`/`save_tuning_notes` not offered in shared (A3). |
| Vault | `vault.rs:5-10, 31-45, 372-380` | FOLD (A5, V6) | Scope `all` refused as env in shared workspaces; only the host-picked keys list (business, V6). `redact` feeds the scrubber. |
| `secret_env` | `app.rs:4531-4545` | FOLD (A5 refuse `all`, V6 keys list) | Fail closed until envscan is OK. |
| Plan usage / usage / efficiency / capacity | `store.rs:205, 270-272, 563-610`; `mcp.rs:1398-1457` | FOLD (A3 hide tools; V6 % + reset only) | R2. |
| Approvals / ask_user / Needs you | `app.rs:2899-2965`; `needs.rs:21-40`; `needs_app.rs` | FOLD (V1 window-only approve card, V3 guest filter, V5 routing) | Every Needs entry gets `audience: Host | Workspace`; guests see only `Workspace` entries of their share (allowlist; fixes the 15-6 HIGH class structurally). |
| Queue / business | `queue.rs`, `mcp.rs:408-545`, `run_approved` | FOLD (A3, V5) | In shared ws `queue_item` refuses `command`/`secrets`; never-list kinds host-only; kind list (V5). |
| Phone API v1 | `api/*` (routes, clients, auth, intents, v1_events, taint) | FOLD (P1 dispatch split, B2 `By::Peer`, V2 GUEST column) | Phone clients unchanged. The host's own phone acts on a shared ws as the host (it can decide guest-caused prompts). Sharing ops are `Coverage::WindowAlways`. |
| Legacy token stack | `web.rs:72-189` | EXCLUDE from the peer layer | Never reachable from a carrier (test + mutation). |
| `/mcp/{key}` | `web.rs:121, 283` | EXCLUDE from the peer layer | Same test. |
| Settings UI | `ui/app.js` settings, `settings_v1_app.rs` | FOLD (V1: relay URL, host display name; V5: switches) | Window only; not settable over v1 or MCP (`request_setting_change` refuses share keys). |
| Notifications | `notify.rs` | FOLD (V1, V5) | Join requests and guest-caused prompts are Needs-you entries → existing ntfy/Telegram paths. No new channel. |
| Pipelines | `pipeline*.rs`, `v1_pipelines.rs` | FOLD (V3 read view; V5 decisions Trusted-only) | R17 "review pipelines" = view; a decision is an approval. |
| Schedules | `app.rs:4765-4850` | EXCLUDE for guests | Not in GUEST routes; host-only. |
| Command chat, xws, message_session/workspace | `xws_app.rs`, `mcp.rs:363-407` | EXCLUDE in shared (A3) | R1, R23. |
| Local AI turns | `local_ai.rs`, `runner.rs:530` | FOLD (B1) | Strictest of local + shared policy; guests can't set backend/model/effort (`guest_field` 400) → closes S2gw LOW C. |
| Preview, image gen | `preview/`, `imagegen*.rs` | EXCLUDE in shared (A3) | Spend the host's quota. |
| Past sessions (`list_past_sessions` …) | `mcp.rs:1171-1240` | EXCLUDE in shared (A3) | Host transcripts from before sharing. |
| `show_media` | `mcp.rs:1004-1018` | HARDEN for everyone (A3) | Fence to workspace root + media dir. |
| Taint | `api/taint.rs` | FOLD (V2) | Guest text is tainted like agent text. |
| Audit log | `app.rs audit` | FOLD | `SHARE_*` lines, host only. |
| Uninstall | `uninstall.rs` | FOLD (V1) | Removes `shares.json`, `joined.json`, peer keys. |
| Downgrade | Store serde | FOLD (A1) | New fields `#[serde(default)]`; Store has no `deny_unknown_fields` (checked). Older versions ignore `shares.json`; a shared workspace opened by an older build runs with its old (bypass) mode → **release note: don't downgrade while sharing**; A1 test `downgrade_ignores_new_fields`. |
| Updates / versions | `updates.rs` | FOLD (P1) | ALPN `orch-link/1`; a mismatched peer gets `refused{update_needed}`. |
| Binary size / installer | 0.8.4 installer 18.9 MB; R49 | FOLD (P2 gate) | iroh measured +11.2 MB last time; gate ≤ +15 MB, measured on the release build in P2; installer unchanged otherwise (no desktop icons). |
| Firewall prompt | iroh UDP bind | FOLD (V1) | Endpoint exists only while a share, invite, joined share or tombstone exists; the window announces the prompt before the first bind; never at startup. |
| Guest-only first run | `setup.rs` | FOLD (V7, optional) | R16. |
| Live-test harness | `docs/live-harness-2026-12-10.md`, `docs/brain-e2e.md` (hidden desktop + own Job Object + CDP) | FOLD (E2E) | No new launcher, no kill code (R44, 12-08 incident). |
| Open tasks | task-21 (phone link), task-23 / `lessons-brain` (Brain v2 S1–S5), scrub sink K1–K4, kill fix part A (thread `killfix`) | FOLD / sequence | §6 merge order. task-21 reuses the client-kind gating (H1), not a transport switch. |
| Docs | `docs/api-design.md`, `docs/phone-client-protocol.md`, README security | FOLD (D) | New `docs/sharing.md` (protocol, threat model, accepted limits). |
| Disk | worktree targets (0.9.0 filled C:) | FOLD (process) | Check free space before each wave; delete merged worktrees + targets at once. |

### 1.3 Requirement rows (harvest R1–R51) → slice

| R | Slice | R | Slice | R | Slice |
|---|---|---|---|---|---|
| R1 one ws only | A3, A5, B1, V2 | R18 name-tag + fence | V2 | R35 dot names write-denied | A2, B1 |
| R2 usage % + reset only | V6 | R19 reconnect, host offline | P1, V2 | R36 allow-once/deny only | V5 |
| R3 business co-owner | Q3 (dev + business, default) | R20 offline queue | V2 | R37 batch decisions host-only | V5 |
| R4 host-picked keys | V6 | R21 revoked notice, Leave | V4 | R38 switch = tool prompts only | V5 |
| R5 Trusted guest | V5 | R22 host display name | V1 | R39 pinned files in commands | **DROPPED** with the command list (Q1) |
| R6 guest approvals | V5 | R23 remote out of own agents | V2 | R40 MCP allowlist | A3 |
| R7/R8 no real names, generic | all (review checklist) | R24 several shares | V1, V2 | R41 disclosure | V5 |
| R9 P2P encrypted | P2 | R25 no cross-locking | V2 (structural) | R42 red team later | after release (§9) |
| R10 public + self-hosted relay | P2, V1 | R26 invite, SAS, IPC approve | V1 | R43 nothing on desktop | E2E |
| R11 Windows only | all | R27 pause/revoke/stop/list | V4, V6 | R44 own-PID job object | E2E |
| R12 plan or API billing | V6 | R28 native Allow one tap | V5 | R45 serialized cargo builds | process |
| R13 cap, default OFF | V6 | R29 Allow clicks Rust-only | V5 | R46 no flaky tests | all |
| R14 409 no_api_credits | V6 | R30 revoked guest learns it | V4 | R47 cheaper | §10 |
| R15 "their work today" | V6 | R31 secret files host-only | B1, V5 | R48 fake CLI only | all |
| R16 guest-only setup | V7 (optional) | R32 host sessions lose bypass/xws | B1, A3 | R49 ≤ +15 MB | P2 |
| R17 guest powers | V2, V3, V5 | R33 kind list / command list | V5 / **DROPPED** | R50 real expiry test | V1 |
| | | R34 never-list kinds | V5 | R51 mutation checks | all |

---

## 2. Architecture

### 2.1 Threat model

- **Authority:** the host's window (wry IPC, `By::Window`) and the host's own signed phone intents. Nothing else.
- **Untrusted:** the guest and the guest's whole Orchestrator (may be modified, may send any bytes); every agent in a
  shared workspace (guest text reaches its context, so assume it is prompt-injected); every file in the shared folder
  (guest-influenced; folder config is code: `.claude/`, `.git/config`, hooks, IDE tasks); the relay and the network
  (see ciphertext + metadata only).
- **Assets that never cross:** other workspaces (anything), vault (all scopes) except host-listed keys, app keys,
  `install_id`, clients/phones, central Brain + lessons (unless ticked), settings, plan/email/money/costs, past
  transcripts, the host's paths and user name, the Command chat, schedules, spend (preview, image gen, queue money).
- **Accepted limits (written up front, shown in the host UI; 0.9.0 lost 9 design rounds finding these late):**
  - L1 Anything the host (or a Trusted guest) approves that runs a program runs as the host's OS user: it can read the
    whole disk, the vault, other workspaces. We disclose; we don't promise a sandbox.
  - L2 Everything in the shared folder is readable by the guest through agents, except deny-listed secret files.
  - L3 Redaction is best effort against encodings; the real control is that secrets never enter shared sessions.
  - L4 Guest-steered agents are prompt-injectable; no guard relies on the model obeying.
  - L5 A guest can spend the host's plan quota up to the cap (cap default OFF, R13; the member row shows usage).
  - L6 The relay operator sees node ids, IP addresses and timing.
  - L7 A host that downgrades to ≤0.8.x while sharing loses containment (release note).
  - L8 Host and guest learn each other's IP addresses: the invite line carries the host's direct addresses and a
    direct QUIC path exposes both ends. Shown in the Share panel and on the guest's join screen before pairing.
    (A relay-only mode is not in this release.)
- **Past transcripts never cross (now guarded, H3):** sessions and transcripts from before `shared_at` are neither
  resumed by a shared session nor served to a guest (§2.7, I16, Q7).

### 2.2 Invariants (each = a test + a mutation check, §5)

| # | Invariant | Enforced at | Test (mutation that must make it fail) |
|---|---|---|---|
| I1 | A shared workspace's sessions never run bypassed and never load folder/user settings or MCP servers | `policy::SessionPolicy::build` | `shared_session_args_are_contained` (mut: return the private policy) |
| I2 | A built-in file tool touches only the root (resolved path), never dot names for writes, never deny-listed secret files; unknown tool names are denied | `policy::hook` | port of 0.9.0 path tests + `unknown_tool_denied` (mut: default branch allow) |
| I3 | A shared session is offered and may call only tools whose `exposure` includes `Shared` | `mcp_tools::TOOLS` → list, call, batch | `every_tool_classified`, `shared_session_cannot_call_unlisted_tool` (mut: skip exposure check in call; in batch) |
| I4 | A client of kind `guest` reaches only v1 rows marked `guest`, over any transport and in either auth form (the check is the first statement of P1's `dispatch`, before the Orch-Intent branch; guests may not send intents) (the check keys on the client kind, not `Transport::Peer`); no client of any kind on a peer link reaches the pairing or preview special routes, and nothing on a carrier reaches `web.rs`, `/mcp` or the token stack (dispatch is the only entry) | `api::routes::GUEST` column (from B2, every row `None` = blocked) checked in `dispatch` by client kind; `remote::session` → `dispatch` only | `guest_kind_reaches_only_guest_rows` exhaustive over ROUTES, each row tried with Orch-Sig AND Orch-Intent (B2: reaches none; V2+: exactly the opened rows, Orch-Sig only; mut: treat `None` as open → B2's run fails; mut: gate only the Orch-Sig path → the intent run fails; mut: drop the column check; mut: key it on `Transport::Peer` → `gating_keys_on_client_kind`'s phone-direct case fails), `peer_refuses_pairing_and_preview_routes` for every client kind (mut: allow one), `carrier_reaches_only_dispatch` (source scan: `src/remote/` calls no web.rs/mcp handler) |
| I5 | A guest's grants name exactly one `WorkspaceId`, scopes ⊆ `GUEST_SCOPES`; `{ws}` must equal it | `clients::check_grants` + gateway | `guest_grant_ceiling` (mut: allow `*`; skip ws equality) |
| I6 | A guest subscriber receives only events stamped with its workspace id **and** whose kind is in `GUEST_EVENTS`, with only that kind's allowed fields; unstamped or unlisted = dropped; the subscription itself passes every gateway step (H2) | `Hub::subscribe_ws` + `share::guest_events::filter` + gateway | `unstamped_event_never_reaches_peer` (mut: treat None as match), `every_event_kind_classified` (source scan of emitted kinds; mut: default-allow an unlisted kind), `client_enrolled_never_reaches_guest` (mut: list it), `guest_event_fields_allowlisted` (mut: pass the whole event), `sub_goes_through_gateway` (mut: serve `sub` as a control frame / skip ws equality) |
| I7 | Every byte to a guest passes the `Guest` profile on K's scrub sink, redact before cut | `scrub.rs` (K1–K4) + `Guest` profile (A4) | K owns `secret_split_never_on_bus`, `hub_tx_is_private`, `sse_and_ws_sites_exact` and the raw-send source scans; this plan adds `guest_profile_on_every_guest_path` (reply, event, error body; mut: send one path through the `Local` profile) and `guest_profile_patterns` (ported egress vectors; mut: drop a pattern) |
| I8 | Prompts caused by guest input go to the host; a guest may answer only what `guest_may_answer` allows, re-checked at answer time from the stored entry | `policy::approval::route` + answer path | port of answer tests + `guest_cannot_answer_host_turn_prompt` (mut: check at gateway only) |
| I9 | `By::Peer` never reads as the user: `is_window`, `is_intent`, `may_start` are false; `name()` = `"guest"`, `who()` = `"a guest (<display name>)"`, `via()` = `"guest:<member_id>"` (there is no `is_user()`; these are the methods that decide, `api/mod.rs:76-125`); a `PeerProof` is constructible only in `src/remote/` | `api/mod.rs` + `remote/proof.rs` | `peer_never_reads_as_user` (every `By` method; mut: return `"user"`/true from any one), `peer_proof_only_in_remote` (source scan; mut: build one in app.rs) |
| I10 | Needs entries reach a guest only with `audience == Workspace` and its ws id, through every path: GUEST rows, the per-entry announce event, and MCP `list_needs_you`/`dismiss_need` in a shared session | `needs_app` filter + `GUEST_EVENTS` + A3 handler | `host_only_cards_never_reach_guest` incl. the join card (mut: default audience Workspace), `needs_announce_event_host_only_filtered` (mut: drop the audience check on the event), `shared_dismiss_need_only_workspace_cards` (mut: skip the audience check in `dismiss_need`) |
| I11 | A revoked member's node id gets `revoked` and nothing else, for 7 days | `remote::session` accept | `revoked_node_gets_only_revoked` (mut: check after dispatch) |
| I12 | Switches/lists load OFF/empty when their HMAC fails | `share::store` | `hand_edited_trusted_loads_off` (mut: skip MAC) |
| I13 | No code path reaches a workspace by fallback | `App::ws -> Option` | `unknown_key_is_none` + compile (ws_of removed) |
| I14 | The guest's own agents, Command chat and MCP never see joined shares | guest side: remote view not in `Store` | `joined_share_absent_from_state_json_and_mcp_lists` (mut: merge the joined view into `Store`) |
| I15 | A request signed by a client of kind `guest` becomes `By::Peer`, only when its signed `client_id` is the client of the active member whose pinned node id the carrier saw (no `PeerCtx`, e.g. loopback → 401); a guest-kind client's Orch-Intent is refused at the entry gate, and `v1_intents::consume`/`consume_chat` refuse a guest-kind client as a backstop (v1.rs:107-108 `Ctx::by()` has no error path: for a guest it yields the `Authed` peer proof, never `By::Client`), so no guest ever becomes `By::Client`; guest gating (the GUEST column, ws equality, Guest scrub profile) keys on the client kind (any transport), never on `Transport::Peer`; the only transport rule is P1's pairing/preview refusal | `api/auth.rs` (kind → By), `share::gateway` step 1 | `guest_intent_is_peer_not_user` (mut: map guest → `By::Client(Intent)`), `guest_client_id_bound_to_node` (another member's valid signature over this node → 401; mut: skip binding), `gating_keys_on_client_kind` (a `phone-direct`-kind test client over the mem carrier passes non-GUEST rows as `By::Client`; a guest over loopback is refused; mut: key on `Transport::Peer` → the phone-direct case fails; mut: drop the kind check → the guest case fails), `guest_kind_without_peer_ctx_refused` (B2: a valid guest signature on loopback → 401; mut: accept a guest without `PeerCtx`) |
| I16 | A session in a shared workspace never resumes a session started before `shared_at`, never loads auto-memory, the user's or an ancestor folder's CLAUDE.md, and no guest path serves a transcript line older than `shared_at`; no turn queued or running, and no inbox item, scheduled resume or notice, from before `shared_at` exists after it (share creation refuses while any is pending, under `App.queues` → `inbox` → `resumes` → `notices`); after it, other workspaces and Command can't deliver into it (refused by source in `xws_put`) | `policy::SessionPolicy` (B1) + transcript read floor (V2/V3) + hook read-deny + share gate (V1) | `shared_turn_never_resumes_pre_share_session`, `shared_session_disables_cli_context` (fake CLI records argv + env), `guest_transcript_read_floor`, `shared_read_thread_floor`, `hook_denies_cli_config_dir`, `share_refused_while_turn_running`, `share_refused_while_turn_queued`, `turn_enqueued_after_share_gets_shared_policy`, `share_refused_while_inbox_or_resume_pending`, `share_refused_while_notices_pending`, `xws_to_shared_thread_refused`, `command_to_shared_refused`, `same_ws_message_orchestrator_in_shared_delivered` (muts: allow the old resume id; drop each flag/env; drop the floor; drop the read-deny; skip the running check; check outside the lock; skip the inbox/resumes/notices check; refuse by target instead of source) |
| I17 | A thread or message created during a turn caused by guest `m` carries cause `Guest(m)`, transitively; revoke+stop, approval routing and usage count read the cause | `Origin` (B2) | `spawned_thread_inherits_guest_cause`, `sent_message_inherits_cause`, `revoke_and_stop_reaches_spawned_threads` (V4) (mut: stamp `Agent` without cause) |
| I18 | Before authentication a peer gets: ≤ 8 unauthenticated connections in total and ≤ 2 per node id, a 10 s handshake deadline, a 64 KiB frame cap, ≤ 5 hello attempts per node id per minute and ≤ 30 overall; unknown node ids get `invite_refused` unless an invite or pending pairing exists, revoked ones get `refused{revoked}` | `remote::session` accept | `preauth_caps` (each limit; mut: remove each), `preauth_frame_cap_64k` (mut: use the 1 MiB cap) |
| I20 | A shared session never loads a file outside the root through the folder's CLAUDE.md / CLAUDE.local.md / `.claude` imports, and can't write `CLAUDE.md` / `CLAUDE.local.md` or any file in the scan's import closure | `policy::imports` scan (B1) at share creation + every shared session start; pathrule write-deny (A2) | `outside_import_refuses_shared_session`, `in_root_import_allowed`, `import_scan_at_share_creation_and_session_start`, `shared_writes_to_claude_md_denied`, `shared_writes_to_imported_file_denied` (muts in §2.7) |
| I19 | A share root is refused if it is a drive root, the user profile root or an ancestor of it; or if it is, contains or sits inside ORCH_HOME, the app's data dir, the CLI's config dir, `~/.ssh`, `%WINDIR%`, `%ProgramFiles*%` or another registered workspace (a folder inside the profile, e.g. a project folder, is fine); checked on the canonical path at share creation and again at every session start | `share::root_check` (V1) + `SessionPolicy` | `share_root_sanity` (table over every class; mut: drop each class), `root_rechecked_at_session_start` (junction swapped after sharing; mut: check at creation only) |

### 2.3 Remote-peer layer (`src/remote/`, reusable by task-21)

```
 carrier (iroh QUIC bi-stream | later: TLS WebSocket)    ← transport identity (node id | SPKI + knock)
   └─ frame codec (u32 BE len ‖ JSON, 1 MiB cap, deny_unknown_fields)  [WebSocket: one message = one frame]
        └─ Session (acceptor) / Link (dialer)
             ├─ pre-auth (I18): ≤ 8 unauthenticated conns, ≤ 2 per node id, 10 s handshake deadline, 64 KiB frames
             ├─ handshake: hello{v, invite…} | resume{v, client_id}  → welcome | refused{code}  (v ≠ 1 → refused{update_needed})
             ├─ req{id,method,target,auth,body_b64} → gateway (§2.6, client kind decides) → api::v1::dispatch(Transport::Peer(PeerCtx), By) → res{id,status,body_b64}
             ├─ sub = req GET /v1/workspaces/{ws}/events (a GUEST row; all gateway steps) → Hub::subscribe_ws(&id)
             │        → GUEST_EVENTS filter (kind + fields) → Guest scrub profile → ev{n,data}
             ├─ in-flight cap 16 per peer, request timeout 30 s, idle ping 20 s / dead 45 s
             └─ ONE close path: Session::close(Reason) writes the close frame, records, drops subscriptions
```

- **Wire = task-21's D2 frame set** (`req/res/ev` + handshake/control), documented once in `docs/sharing.md` §Link and
  later referenced from `docs/phone-client-protocol.md`. **ALPN / subprotocol is the versionless `orch-link`, fixed
  forever**; the protocol version travels in `hello`/`resume` (`v`), so a mismatched peer always completes TLS and gets
  `refused{update_needed, min, max}` instead of a bare handshake failure (a versioned ALPN fails before any frame).
  There is no control frame that reaches the Hub: subscriptions are `req` rows.
- **`api::v1::dispatch`** (P1): `v1.rs:279-311` split into `gate_http` (Host/Origin, loopback only) and
  `dispatch(ctx, req)` (everything after, i.e. the route lookup, the Orch-Intent branch at v1.rs:331-343 and the inner
  per-route `dispatch` at v1.rs:408). **Its first statement is the guest gate (B2), ahead of the intent branch, so
  signed requests and intents both pass it:** a guest-kind client sending Orch-Intent → 401 (guests never use
  intents; GUEST rules are Orch-Sig only); on a guest member's link, a claimed client that isn't that member's → 401;
  then the GUEST column below. A `guest` client's signature is valid only with a `PeerCtx` whose pinned
  node id matches its member (I15), so on loopback (no `PeerCtx`) it's refused with 401: that's the kind rule, not a
  transport rule (B2, `guest_kind_without_peer_ctx_refused`). **Who may reach which row is decided
  by the client kind, not the transport:** a `guest` client reaches only GUEST rows (I4, I15); any other kind keeps
  today's v1 rules. The GUEST column exists from B2 with every row `None` (a guest reaches nothing until a V-slice
  opens a row). On `Transport::Peer` dispatch refuses only the pairing and preview special routes, for every
  client kind (so task-21's `phone-direct` client over a carrier passes non-GUEST rows as `By::Client`). This is
  exactly task-21's O4 factoring, done once here.
- **Double auth:** transport identity (iroh node id pinned per member) AND v1 `Orch-Sig` / `Orch-Intent` on every
  request (same nonces, ts window, per-key caches as loopback), AND the binding: the signed `client_id` must be the
  `client_id` of the member whose node id the carrier saw (I15).
- **PeerKind** on `clients::Client.kind`: `"guest"` (this plan) and later `"phone-direct"` (task-21). **The kind, not
  the transport, decides authority (H1):** `api/auth.rs` turns a verified signature from a `guest` client into
  `By::Peer(PeerProof)` (via `remote::proof`, the only constructor) and refuses it without a `PeerCtx`; any other kind
  keeps today's `By::Client(ClientProof)`. GUEST row gating, the ws equality and the Guest scrub profile key on
  `client.kind == guest`. task-21's `phone-direct` client on `Transport::Peer` therefore acts as the user's phone
  (`By::Client`), and reuses the carrier, frames, session and dispatch unchanged.
- **Link state machine** (`remote::linksm`, pure, table-tested):

| State | Event | Next | Action |
|---|---|---|---|
| Idle | start | Dialing | — |
| Dialing | ok | Handshaking | send resume |
| Dialing | err | Backoff | delay = min(60 s, 2×prev), first 1 s |
| Handshaking | welcome | Online | mark online, flush offline queue in order |
| Handshaking / Online | refused{revoked} | Revoked | stop forever; UI "revoked", read-only cache, Remove |
| Handshaking | refused{update_needed} | UpdateNeeded | stop dialing; UI "the host runs another version", Retry/Remove |
| Handshaking | refused{other} | Backoff (cap 60 s) | — |
| Online | stream end / ping dead | Backoff | backoff resets only after ≥ 60 s Online |
| any but Revoked | user Leave | Left | send leave intent (≤ 5 s), then delete keys locally regardless |
| Backoff | timer | Dialing | — |
| (derived) | not Online ≥ 15 s | — | UI "host offline" |

- **Revoke delivery (replaces 0.9.0's 8-round tell loop):** host sets `revoked_at` (window IPC) → if connected,
  `Session::close(Revoked)` sends `refused{revoked}` then waits ≤ 2 s for the guest's close (relfix lesson: the guest
  closes only after the host's frame). If not connected, the **tombstone** answers the next dial with `refused{revoked}`.
  Tombstones keep the endpoint up for 7 days (R30), then are dropped. No in-memory "told" flags.

### 2.4 Transport and pairing

- **iroh** (exact-pinned latest 1.x at P2, features `tls-ring`, no defaults; re-measure size), 0-RTT off, discovery
  off, dial by node id + relay URL + last direct addresses. Relay setting: empty = public relays, a URL = self-hosted,
  `none` = direct only (LAN; also what tests use: loopback addresses, no relay; no test-only switch needed).
- **Keys:** host node key per install, guest node key + P-256 `read_key`/`sign_key` per joined share, all DPAPI via
  `app_keys.rs` (`AppKey::PeerNode`, per-share keys in `joined.json` as DPAPI blobs).
- **Pairing (port of the reviewed commit-then-reveal):** invite line `orch-share:v1:<host node>:<relay>:<addrs>:
  <invite_id>:<secret>:<install_id>`; host stores sha256(secret), single use, 24 h (injectable clock → R50 real
  expiry test without sleeps). hello(bundle, commit) → nonce_h → reveal → both show SAS (6 digits) from their own
  TLS-seen ids → host approves **in the window only** (IPC; the join Needs-you card is `audience: Host` and its
  decision is `Coverage::WindowAlways`: the host's phone sees it read-only, "approve on the PC", because the SAS check
  needs both screens) → welcome{member_id, client_id, ws_id, ws_alias, host_name, install_id, billing}. Pending pairing
  expires 10 min after hello. One refusal code `invite_refused` (no oracle). Domain labels and vectors from
  `api-vectors.json`.
- **Unauthenticated peers** are capped before any parsing beyond the frame header (I18). The endpoint accepts only
  while a share, invite, joined share or tombstone exists (§1.2 firewall row).
- **Never sent to a guest:** host paths, user name, email, plan name; `ws_alias` is host-chosen (default "Shared
  workspace"), `host_name` is the new setting (default "the host", R22).

### 2.5 Identity and data

- `WorkspaceId` in `ProjectNotes.id` (created lazily, survives renames); registry maps id ↔ canonical path
  (`std::fs::canonicalize` = final path by handle); `same_path` becomes a wrapper over canonical compare (no 120-site
  churn: once access goes through ids there's no isolation gain).
- **Host** `<ORCH_HOME>/shares.json` (owned by `src/share/store.rs`, not `store.rs`): `shares[{ws_id, alias, kinds,
  keys, billing, cap, mac}]`, `members[{member_id, client_id, node_id, display_name, state (active|paused|revoked|
  left), approve, trusted, created_at, revoked_at, last_seen, mac}]`, `invites[{id, ws_id, secret_hash, expires,
  used}]`, `tombstones[{node_id, until}]`. `mac` = HMAC-SHA256 (DPAPI app key) over the security fields (W13).
- **Guest** `<ORCH_HOME>/joined.json`: `joined[{share_ref, host_node, relay, addrs, client_id, keys (DPAPI), ws_alias,
  host_name, state, queue[≤50 {turn_id, thread, text, ts}]}]`. Never merged into `Store` (I14).
- **Provenance:** `Origin { Host, HostPhone(fp), Guest(member_id), Agent { key, cause: Option<Cause> }, Schedule }`
  with `Cause::Guest(member_id)`, on each message and turn; `ThreadRow.created_by: Origin` set server-side at creation
  (revoke-and-stop uses it, never "first message").
- **Cause propagation (I17):** a turn's cause is `Guest(m)` if any input it consumed came from guest `m` or carried
  cause `Guest(m)`. Everything an agent does during that turn inherits it: `spawn_thread` (the new thread's
  `created_by = Agent{key, cause: Guest(m)}`), `send_to_thread`/`message_orchestrator` (the message's cause), queue
  items, prompts. Readers: revoke+stop (V4: stops threads created by or running a turn caused by `m`), approval routing
  (V5: a prompt from a turn caused by a guest is guest-caused), usage counting (V6). A turn with inputs from two
  guests carries both causes (a small set, ≤ members).

### 2.6 Guest gateway (host side, per request; `src/share/gateway.rs`)

1. carrier node id → live, non-revoked member with an active client (else `refused`), and the request's signed
`client_id` == that member's `client_id` (else `401`, audit line; I15); the client's kind is `guest`, so every later
step applies; 2. route row has `guest: Some(rule)` (allowlist); 3. auth kind matches the row (GUEST rules are Orch-Sig only; a guest intent was already refused by the entry gate); 4. `{ws}` == member's
`ws_id` (ws ids only on Peer; never `orch_key`); 5. paused → `423` for every row except reads and `leave` (L10 lesson:
answers count as work); 6. `dispatch` with `Transport::Peer` and `By::Peer`; 7. sends go via `v1_send` with
`Origin::Guest`, text fenced `[guest <name>] …` and tainted; `backend/model/effort/permission/cwd` fields → `400
guest_field`; 8. reply through the `Guest` scrub profile. **The events subscription is the GUEST row `GET
/v1/workspaces/{ws}/events` and takes steps 1-6 like any row** (H2); its stream then passes `GUEST_EVENTS` (kind
allowlist + per-kind field allowlist; a Needs event passes only with `audience == Workspace`; `client_enrolled`,
`client_revoked`, settings, plan, usage-detail and every unlisted kind are host-only) and the Guest profile. A
transcript row or event older than `shared_at` is never served (read floor, I16).

### 2.7 Containment (`src/policy/`, every session in a shared workspace, host's and guest's)

`--permission-mode default` + `--permission-prompt-tool mcp__app__approve`; `--setting-sources=` + the app-owned
settings file (outside the folder, bytes checked before launch, as local turns do today); `--strict-mcp-config`;
PreToolUse hook `orchestrator.exe --policy-hook` (exit 0 allow, 2 deny on any error, watchdog): tool-name allowlist
(Read, Glob, Grep, Edit, Write, MultiEdit, NotebookEdit, TodoWrite → path rule; Bash, PowerShell, WebFetch,
WebSearch → `ask`; `mcp__app__*` → MCP table; everything else incl. `Agent`/`Task` → deny); read-deny over secret
places (`.env*`, keys, ORCH_HOME, `~/.ssh` …, other workspaces); write-deny on dot names at any depth, `**/HEAD`, IDE
project files; env: no vault `all` secrets (only listed keys, V6). Reads inside the root are allowed by the hook
without a prompt (Q5).

**Context the CLI loads by itself (H3, I16).** The hook and the MCP table never see these, so the policy shuts each
one off at launch; a shared session that can't shut one off doesn't start (fail closed):

| Source | How it is shut off | Proof |
|---|---|---|
| Resumed pre-share sessions (`runner.rs:420-423` `--resume`/`--resume-session-at`) | Each share has `shared_at` and a `share_epoch` (new on every share create). A thread's `session_id` is stored with the epoch it was started in; a turn in a shared workspace passes `--resume` only for a session of the current epoch, otherwise starts fresh (no summary of the old session is injected). Unsharing and re-sharing starts a new epoch. | `shared_turn_never_resumes_pre_share_session` (mut: ignore the epoch) |
| The app's own transcripts (v1 thread/messages rows, MCP `read_thread`, `list_threads` previews, Needs history) | Read floor: guest rows and shared-session MCP reads return only lines with `ts ≥ shared_at` (Q7). `list_past_sessions` and friends are not offered in shared sessions (A3). | `guest_transcript_read_floor`, `shared_read_thread_floor` (mut: drop the floor) |
| The CLI's own transcripts and memory files on disk (under its config dir) | Hook read-deny on the CLI's config dir (resolved like the other secret places), so `Read`/`Grep` can't reach them. | `hook_denies_cli_config_dir` (mut: drop the entry) |
| Auto-memory | Forced off for every shared session, whatever Brain v2 D10's switch or memory-file card says (strictest wins), with the per-session env var or flag Brain v2 S4 confirms from the CLI's documentation. | `shared_session_disables_cli_context` (fake CLI records env; mut: honour D10's "keep on") |
| User CLAUDE.md and ancestor-folder CLAUDE.md files (the CLI walks up from the cwd) | The documented mechanism that keeps these out of a session (candidates to confirm: what `--setting-sources=` covers, a documented flag or env var). **B1 starts with a CLI probe** (documentation + `--help` only, no turns): for each source in this table it records the documented mechanism in the slice notes. A source with no documented mechanism → STOP AND ASK; share creation stays refused until it's settled. The shared folder's own CLAUDE.md stays loaded (guest-visible content; L4). | `shared_session_disables_cli_context` (fake CLI records argv; mut: drop each flag) + the real-CLI canary D2b (Q11) |
| A turn already queued or running when sharing starts (private policy, possibly bypassed, with pre-share context; its later events would pass the `shared_at` floor), **and pre-share work held outside the queue** (the orchestrator inbox `App.inbox`, scheduled resumes `App.resumes`, `app.rs:422, 434, 1045-1060`), which would enqueue after `shared_at` carrying pre-share thread text | **Share creation refuses while any work is queued or running in that workspace, or any of its threads has inbox items or a scheduled resume** ("stop or wait for N threads / clear N pending items, then share"), no waiting. The same critical section also takes `App.inbox`, `App.resumes` and `App.notices` (`app.rs:428`; finished-turn notices, incl. ones naming other workspaces) and refuses while any holds an item for the workspace; lock order `queues → workers → inbox → resumes → notices → share registry` (the builder greps for any existing path that takes two of these in another order; one found → stop and ask). **After sharing, outside text is refused by source in `xws_put`** (`app/xws_app.rs:397-410`, the one function both cross-workspace messages and Command delivery use, command_app.rs:192): target workspace shared and source ≠ that workspace → refused with a reason to the sender, for thread and orchestrator targets alike; the source check reads the registry under the lock of the holder it inserts into, i.e. **inside `deliver`/`enqueue` (`app.rs:1326`, `1141`; the `queues` lock) for thread targets and inside `post_news` (`app.rs:1880`; the inbox lock) for orchestrator targets**, because `xws_put` can't hold `queues` across `deliver`. `xws_put` returns `()` today, so V1 changes it to return a `Result` and `cmd_message` (command_app.rs:192) and the cross-workspace caller (xws_app.rs:391) report the refusal; **the refusal happens before the approval card is shown, not after the user approves**. **Second Command path, allowed on purpose:** `cmd_draft_user` (IPC-only) delivers straight to the target orchestrator (`self.deliver`, src/app/command_app.rs:443-444); it is not refused because the user reviews and may edit the draft text before sending, so it is the host's own reviewed steer path (tested: `command_draft_to_shared_delivered`). **Refusal text (share creation):** when notices block a share the message tells the host how to clear them: finished-thread notices stay until the orchestrator's next turn, so "let the orchestrator take a turn, or dismiss the notices, then share". **Unchanged on purpose:** same-workspace `message_orchestrator` (`post_news`, app.rs:1880) and usage-limit resumes (`schedule_resume`) are the shared workspace's own post-share work and keep working. The check and the write of `shared_at`/`share_epoch` to the in-memory share registry happen in one critical section under `App.queues`, the lock `enqueue` (`app.rs:1141-1150`) already holds when it marks a worker busy; so a worker either started before (share refused) or starts after and builds its policy from the shared registry. Lock order `queues → workers → share registry`, as `enqueue`. Pre-share Needs entries keep their default `audience: Host`. | `share_refused_while_turn_running`, `share_refused_while_turn_queued`, `turn_enqueued_after_share_gets_shared_policy` (explicit sync point between the check and the write; mut: check outside the lock → the race test fails; mut: skip the running check), `share_refused_while_inbox_or_resume_pending`, `share_refused_while_notices_pending` (mut: skip each of the three checks), `xws_to_shared_thread_refused`, `xws_to_shared_orchestrator_refused`, `command_to_shared_refused`, `command_draft_to_shared_delivered`, `xws_source_check_race` (sync point between the check and the insert inside `deliver`/`enqueue` and `post_news`; mut: check in `xws_put` outside the holder's lock → the race test fails) (mut: check only the news/orchestrator path → the thread test fails), `same_ws_message_orchestrator_in_shared_delivered`, `usage_limit_resume_in_shared_runs` (mut: refuse by target instead of source → both fail) |
| The shared folder's own `CLAUDE.md`, `CLAUDE.local.md` (any depth), `.claude/` rules and their `@` imports (the CLI follows imports, incl. `~/…` and absolute paths, and loads nested CLAUDE.md files when it reads in a subfolder) | They stay loaded (folder content, L2/L4), but (1) **write-deny** `CLAUDE.md` and `CLAUDE.local.md` at any depth, case-insensitive, in shared sessions (A2's pathrule; `.claude/**` is already a dot name), **and every file in the import closure** (rev 4: the scan returns the canonical set of in-root files it reached; `SessionPolicy` writes it into the hook's per-session policy file outside the folder; the hook denies Edit/Write/MultiEdit/NotebookEdit on any of them), so a guest-steered agent can't add an outside import to an imported file mid-session either; Bash writes are host-approved (L1); (2) an **import scan** (`policy::imports`, B1) at share creation and at every shared session start: walks the root's CLAUDE.md / CLAUDE.local.md / `.claude/**/*.md`, follows in-root imports recursively (the documented depth limit, recorded by the B1 probe), and resolves every `@` token with A2's resolver; any import that resolves outside the root, or can't be resolved, **refuses** the share or the session (fail closed) with a host Needs card naming the file and line. The B1 probe records the documented import syntax, which files the CLI loads, and whether it re-resolves imports mid-session (lazy nested CLAUDE.md, after compaction); with the closure write-denied that can't add an outside file through built-in tools, and a Bash write is a host-approved command (L1). Anything the probe can't confirm → stop and ask. | `shared_writes_to_claude_md_denied` (Edit/Write/MultiEdit on `CLAUDE.md`, `sub/claude.local.md`; mut: drop the names), `outside_import_refuses_shared_session` (`@../x.md`, `@~/x.md`, absolute, a junction, an in-root chain ending outside, an unresolvable token; mut: skip recursion; mut: skip the `~` form; mut: allow unresolvable), `in_root_import_allowed`, `import_scan_at_share_creation_and_session_start` (mut: scan at creation only), `shared_writes_to_imported_file_denied` (`@docs/notes.md` from CLAUDE.md, and a file two imports deep: Edit/Write denied; mut: deny the two names only) + D2b rows (4)–(6) |

### 2.8 Approvals

`policy::approval::route(entry)`: a prompt from a turn whose origin is not `Guest` and whose cause set is empty →
host only (as today). Origin `Guest` or cause `Guest(m)` (I17) → host always may answer (window, signed phone); the guest may answer iff `guest_may_answer(member, stored
entry)`: plain `ask_user` → always; approve switch ON → known-safe tool prompts (Edit/Write passing the path rule;
read-only listings; not git) and listed kinds (business); Trusted ON → anything except the never-list (secrets,
spend/money/payment, outbound kinds R34, effort above cap, settings, other workspaces, share switches, batch queue
decisions). Allow-once/deny only. Switch and Trusted are set only in the native Allow (click-only confirm; R28/R29,
Rust-tested). Turning the switch OFF turns Trusted OFF. Guest answer text is fenced (s15-2 lesson).

### 2.9 Billing and usage

Default the host's plan. Per share: `billing: plan | api` (api = guest-origin turns forced onto the API backend via
`thread_backend_for`; no key → `409 no_api_credits` + host Needs-you); cap default OFF (plan: hold guest sends at ≥ N %
of the 5-hour window; api: daily amount shown to the guest as %). Guest sees 5-hour/7-day % and reset times only.
Member row: turns started + API-equivalent cost today, counted incrementally at `record_usage` with `Origin::Guest`
(no transcript scans; 15-6 scaling lesson).

### 2.10 Offline, several shares, host-also-guest

Guest chat queues offline (≤ 50, cancellable, in order, fresh signatures at send, `turn_id` dedupe on the host);
approvals and answers never queue (refused offline). Several joined shares = several `joined` rows, several links.
A host who also joined someone's share keeps full local cards: guest views live in their own container and ops
(`share_guest_*`), never a global mode flag (IA F1 fixed by structure).

---

## 3. Root causes of 0.9.0 and the fix built into this plan

| Root cause (harvest §3.6) | Fix here |
|---|---|
| Slices by layer; UI built on fake replies; 26/47 paths broken | Vertical slices (§4 V1–V7); S0 contract harness first; fixtures are generated by real handlers; UI tests may only load the generated file; a slice is "done" only when its UI path passes the in-process two-App test through `handle_ipc`. |
| Denylist parsing (command list, 7 rounds) | Command list dropped; every gate is an allowlist table with an exhaustive classification test. |
| Revoke/reconnect bolted on late | Link state machine + tombstones specified here, built in P1/V4, tested as a table. |
| Scope creep after "done" | Every R-row mapped (§1.3); anything new = a plan amendment the orchestrator approves. |
| Parallel branches + long release branch | Slices FF-merge to main in order; one review log `docs/review-log-sw2.md` (where the plan review is logged) listing every hash. |
| Ad hoc live harness caused the 12-08 incident | Existing hidden-desktop launcher only; no kill code in the feature or tests. |
| Notes written from the plan | CHANGELOG lines cite an E2E evidence row each. |
| LOWs deferred into nit rounds | LOWs fixed inside the slice before merge. |
| Flaky e2e (background fetches, close races) | Deterministic test hooks (injectable clock, explicit sync points), no sleeps; a flake is FIX-REQUIRED. |

---

## 4. Slices

Conventions for every slice: tests with `cargo test -q` (smallest set while iterating); every guard gets a mutation
check run by builder AND reviewer (listed); each slice ends with a **wiring audit**: for each new item, who calls it
(file:line) and which test proves the call; `node --check` on touched JS; the privacy scan; review per §6. Line ranges
are at 2680a21.

### Wave 0

**S0 Contract harness** (Opus builder, small; review Opus medium)
- Files: new `tests/share_contract.rs`, new `tests/ui_node.rs` (stub-DOM node runner extracted from
  `tests/pipe_phone_ui.rs:17-40`, which then uses it), new `src/share/ops.rs` (empty `pub const SHARE_OPS:
  &[ShareOp]` + `dispatch(op)` that refuses any name not in the table; V-slices append rows), `src/api/routes.rs:363-411`
  (`main_ops()` unions the `SHARE_OPS` names, so `ipc_coverage_is_complete`, already strict at 2680a21, covers
  them), new `tests/fixtures/share_replies.json` (empty, generated).
- Why the change from rev 1: `ipc_coverage_is_complete` is already strict; the real gap is that V1's single `share_*`
  dispatch line in `handle_ipc` would hide every share op from the source-parsed `main_ops()`.
- What: (a) every `ipcCall('share_…')` in `ui/share/*.js` exists in `share::ops::SHARE_OPS` and vice versa;
  (b) `UPDATE_FIXTURES=1` writes replies produced by real handlers; without it, a stale fixture fails; (c) GUEST route
  rows ↔ guest UI calls checked both directions — V2 owns this item, with its own scanner (the guest UI calls v1 routes, not `ipcCall`); (d) `ui_node::run(js_files, fixture)` for UI tests.
- Tests: the harness self-tests with a dummy op table (a missing handler fails; a hand-edited fixture fails);
  `share_ops_in_ipc_coverage` (a planted test-only share op without an IPC_COVERAGE row fails);
  `unknown_share_op_refused`.
- Mutations: drop the `SHARE_OPS` union from `main_ops()` → `share_ops_in_ipc_coverage` fails; let `share::ops::dispatch`
  fall through on an unknown name → `unknown_share_op_refused` fails.

### Wave A (parallel; ≤ 4 worktrees)

**A3 MCP tool table (W5) — first** (Opus; review Opus HIGH; 8–12 h build, the longest slice, on the critical path)
— *gated: starts after Brain v2 **S3** merges (S3 edits `mcp.rs 692-712, ~1490-1506`, one-line calls at
`1057/1066, 1102-1104, 1577` and `send_to_thread`, and adds `brain_policy.rs`, whose `hidden_tools(role)` /
`visible` helpers the table calls instead of re-implementing them). A3 does not wait for K or B0.*
*K2 also edits mcp.rs: two test lines, `mcp.rs:2310, 2379` (`.tx.subscribe()` → `.subscribe()`), in the test
module (from `:1781`), below every A3 range (≤ 1611). A3 leaves that test module in mcp.rs (it moves production
code only). A3 and K2 merge serially: whichever merges second merges main into its branch first, re-points those two
lines if they moved, re-runs the suite and gets a diff-only re-review of the merge commit (scrub plan rev 3.1 §7 rule).*
- Files: new `src/mcp_tools.rs` (the table, schemas moved from `mcp.rs:15-221, 306-819`), `src/mcp.rs:249-293,
  964-1611` (call becomes table lookup + per-tool handler fns; `may_call`/`session_tools`/`batch_one` derived), new
  `src/exposure.rs` (`enum Exposure { Private, Shared }`, `App::exposure(&WorkspaceId|&str)`; `Shared` only from the
  share registry, which arrives in V1 — until then reached only by tests).
- Signatures: `pub struct ToolSpec { name: &'static str, schema: fn() -> Value, audience: Audience, exposure:
  &'static [Exposure], batch: Batch, handler: Handler }`; `pub fn offered(app, key) -> Vec<&'static ToolSpec>`;
  `pub fn may_call(app, key, name) -> Result<&'static ToolSpec, String>`.
- Behaviour unchanged for private sessions (golden test: tools/list per caller kind identical to 2680a21's lists,
  generated before the move). `show_media` fenced to root + media dir for everyone.
- Shared allowlist (only these): `approve, ask_user, update_plan, show_media (fenced), message_orchestrator,
  request_user_action, list_needs_you, dismiss_need (only entries with audience Workspace of this ws; the audience
  field arrives in V1, until then shared sessions get none), batch` + orchestrator's own-thread tools (`spawn_thread,
  send_to_thread, list_threads, read_thread (read floor `shared_at`, I16), wait_for_threads, configure_thread` minus
  model/backend args, `set_estimate, task_*`) + `brain_search/read/write` (ws vault only, A5) + `pipeline_update` +
  business `queue_item` (no command/secrets), `list_approved, complete_item`. **`stop_thread` is `Private` only** here;
  V4 flips it to `Shared` after kill fix part A merges (W15). Everything else: not offered, not callable.
- Tests: `golden_tool_lists_unchanged`, `every_tool_classified` (exhaustive), `shared_session_cannot_call_unlisted_tool`
  (direct + batch), `show_media_outside_root_refused`, `shared_dismiss_need_only_workspace_cards`,
  `shared_stop_thread_not_offered_before_killfix`. Mutations: drop the exposure check in `may_call`; in `batch_one`;
  let `offered` ignore exposure; remove the fence; skip the audience check in `dismiss_need`; mark `stop_thread`
  Shared.

**A1 Workspace identity (W1)** (Opus; review Opus medium)
- Files: new `src/workspaces.rs`; `src/store.rs:446-470` (`ProjectNotes.id`, `same_path` → canonical wrapper);
  `src/app.rs:368-372` (doc: legacy alias), `src/app.rs:600-640` (registry on App, `App::ws(key) -> Option<Workspace>`
  added; old functions removed in B0). `app.rs:600-640` sits next to Brain v2 S1's start hook (`app.rs 599`): A1
  merges after S1, merging main into its worktree first (conflict → diff-only re-review).
- Signatures: `pub struct WorkspaceId(String)`; `pub struct Workspace { pub id: WorkspaceId, path: PathBuf }`
  (path private; `fn path(&self)` crate-only); `App::ws_by_id(&WorkspaceId) -> Option<Workspace>`.
- Tests: `id_stable_across_restart_and_rename`, `ids_unique_10k`, `canonical_forms_equal` (case, trailing slash,
  `\\?\`, 8.3 if available), `unknown_id_is_none`, `downgrade_ignores_new_fields`. Mutation: fallback to the
  window's workspace → `unknown_id_is_none` fails.

**A2 Policy core port (W8)** (Opus; review Opus HIGH)
- Files: new `src/policy/mod.rs`, `src/policy/pathrule.rs`, `src/policy/hook.rs`, `src/policy/safelist.rs` (ports from
  `park-090` via `git show`, tests verbatim + new); `src/main.rs:1115-1121` (`--policy-hook` early dispatch, no UI).
- Adds: tool-name allowlist in the hook (unknown → deny); dot-name write-deny (R35); write-deny on `CLAUDE.md` and
  `CLAUDE.local.md` at any depth, case-insensitive (I20); a pub resolver the import scan reuses.
- Tests: the 0.9.0 path suite; `unknown_tool_denied`; `hook_error_exits_2`; `watchdog_denies`. Mutations: each alias
  check (8.3, ADS, trailing dot, device names, UNC), the final-path step, the dot-name rule, default-allow, the
  CLAUDE.md / CLAUDE.local.md names (`shared_writes_to_claude_md_denied`).
- **B1 notes from the A2 review (review-sw2-a2, not fixed in A2):**
  - B1's CLI probe must confirm that `"onFailure": "block"` (`policy/hook.rs` `settings_json`) is a real hook key
    of the CLI; if it isn't, record what a failing hook does and rely on exit 2 + the `ask` floor.
  - B1 must pass `--strict-mcp-config`: the hook gives every `mcp__app__*` name no decision (`policy/hook.rs`
    `decide`), trusting that only the app's own MCP server can be named `app`.
  - Residual risks the path rule doesn't close: hard links (a file inside the root hard-linked to one outside
    resolves inside), and the gap between the hook's check and the CLI's open (a link swapped in between).

**P1 Link core** (Opus; review Opus HIGH)
- Files: new `src/remote/{mod,frame,wire,session,linksm,mem}.rs` (`mem` = in-memory carrier for tests);
  `src/api/v1.rs:279-311` (`gate_http` + `pub(crate) async fn dispatch(ctx: DispatchCtx, req) -> Response`),
  `src/api/mod.rs` add `Transport` enum (no `By` change; that's B2).
- Signatures: `#[async_trait] pub trait Carrier { async fn recv(&mut self) -> Option<Result<Bytes>>; async fn
  send(&mut self, Bytes) -> Result<()>; fn peer(&self) -> TransportId; }`; `pub fn step(s: LinkState, e: LinkEvent)
  -> (LinkState, Vec<Action>)`.
- Peer rule (rev 3): on `Transport::Peer`, dispatch refuses only the pairing and preview special routes; P1 adds no
  row allowlist by transport. The GUEST column and its client-kind check arrive in B2 with **every row blocked**
  (rev 4); V1 (the first slice that creates guest members) merges after B2, and V2–V6 only open rows. So there is no
  build on main where a paired guest reaches an unopened v1 row.
- Adds (rev 2): pre-auth caps in the acceptor (I18); `v` in `hello`/`resume` with `refused{update_needed, min, max}`;
  `sub` exists only as a `req` row (no control frame reaches the Hub).
- Tests: frame caps + fuzz (port); `linksm_table` (every row of §2.3 incl. UpdateNeeded); `in_flight_cap_16`;
  `one_close_path` (all exits go through `close`); `peer_refuses_pairing_and_preview_routes` (every client kind),
  `peer_non_guest_kind_passes_other_rows` (a test `phone-direct`-kind client over the mem carrier reaches a normal
  v1 row; mut: refuse non-GUEST rows on Peer), `carrier_reaches_only_dispatch`; `preauth_caps`,
  `preauth_frame_cap_64k`, `old_version_gets_update_needed`, `no_control_frame_subscribes`; loopback behaviour
  unchanged (existing v1 suite green). Mutations: frame cap before parse; backoff reset on connect; skip in-flight cap;
  remove each pre-auth limit; check `v` after dispatch; accept a `sub` control frame.

### Wave B (≤ 4 parallel; B0 waits for K)

B1, B2 and P2 build as soon as their predecessors merge; they don't depend on B0 or K. A4 and A5 wait for K1–K4.
B0 waits for K (scrub plan §7: "K1–K4 merge before SW2 B0 … never build both").

**B0 Lookup sweep (W2) + Brain key rename** (Opus; review Opus medium) — alone, short, mechanical. **After scrub
sink K1–K4 merge** (never built while K builds), after A3 (so it sweeps the call sites in their new `mcp_tools.rs`
home) and Brain v2 S1+S3 (both touch the same app.rs/mcp.rs call sites); **must merge before V2** (I13 must hold
before any guest request reaches a workspace). While B0 is in review no other SW2 slice merges; slices still building
merge main after it (compiler-guided).
- Files: `src/app.rs:616-640` (delete `ws_of`, `ws_of_known`), the 65 + 9 call sites (app.rs, mcp.rs / mcp_tools.rs,
  app/*.rs, api/*.rs): each either handles `None` (error/skip with a reason) or uses `ws_by_id`. Brain v2 D2's
  `ws_key(ws)` (S1's helper behind every `conv_key`) returns the `WorkspaceId`, with a one-time rename of existing
  `brain_converted` keys from path to id (Brain v2 D2 names this step as SW2's).
- Tests: `unknown_key_is_none`, `mcp_call_with_stale_key_refused`, `v1_unknown_thread_404`,
  `brain_converted_keys_renamed_once` (rename idempotent, no re-conversion, no duplicate notes). Mutations: reinstate a
  fallback in `App::ws` → those fail; run the rename on every start without its done-marker → duplicate-key assertion
  fails.
- Also (review-sw2-a1 LOWs): (a) drop A1's `// B0 removes this cfg(test)` lines (`Workspace`, `App::ws`,
  `App::ws_by_id`, the app.rs import); (b) save the store after `App::ws` creates an id (`app.rs:650`, `notes_mut`
  makes it in memory only), so an id is on disk before any id leaves the app (V1: before `shares.json` or a guest
  gets it); (c) re-key the notes entry (and its id) when a workspace folder is renamed, then replace the hand-moved
  `projects` step in `id_stable_across_restart_and_rename` with that rename path.

**B1 SessionPolicy (W6, W7) + CLI-loaded context (H3)** (Opus; review Opus HIGH) — after A2, A3 and **Brain v2 S4**
(S4 edits `runner.rs ~495-515`, the session env for auto-memory; B1 builds the policy on top of it)
- Step 0, **CLI probe** (documentation + `--help`, no turns, no real session): record in the slice notes the documented
  mechanism for each §2.7 "context the CLI loads" source. Any source without one → STOP AND ASK (shared sessions stay
  unbuildable: `SessionPolicy::for_turn` returns an error for a shared ws until each source has a mechanism).
- Files: `src/runner.rs:20-75` (TurnSpec: `policy: SessionPolicy` replaces `local_settings_dir`/`strict_mcp`/
  `permission_mode` loose fields), `:375-423` (args and resume from policy), `:530-560`, S4's env block; `src/app.rs:1600-1660`,
  `2154`, `2579`, `2761`, `2798-2800`, `2831-2860` (callers build the policy); `src/store.rs` permission migration
  (explicit value) and `session_epoch` on the thread's session id; new `src/policy/session.rs`; new
  `src/policy/imports.rs` (I20 scan, called by `for_turn` for a shared ws and by V1's share creation; returns the
  import closure, which `for_turn` writes into the hook's per-session policy file for the write-deny);
  `src/policy/hook.rs` (A2's file; rev 5: B1 teaches the hook to read the closure from that per-session file and
  deny Edit/Write/MultiEdit/NotebookEdit on any path in it; a missing or unreadable file in a shared session → deny,
  exit 2); the CLI config dir added to the hook's read-deny (`src/policy/pathrule.rs`, A2's file, one entry). The probe (step 0) also records
  the documented import syntax, recursion limit and the memory files the CLI loads from a folder.
- **Gap from A3 (review-sw2-a3b, accepted as deferred here):** a symlink *inside* the workspace that points to a network
  path (`\\host\share\...`) is still followed by A3's checks that resolve links: the `show_media` fence
  (`mcp::media_fence` + `imagegen::inside`) and shared `spawn_thread`'s cwd check (`mcp::cwd_inside`). Resolving it makes
  Windows connect to that host. Junctions can't point at a network path, and symlinks need the symlink privilege, but a
  shared session must not be able to make one: the hook denies creating a link (`mklink`, `New-Item -ItemType
  SymbolicLink`, and the like) whose target is a UNC or device path (`plan_exec::is_unc_or_device`).
- Signature: `pub fn SessionPolicy::for_turn(app, ws: &Workspace, row, backend) -> Result<SessionPolicy, String>`
  (strictest of local + shared; carries `resume: Option<SessionId>` already filtered by the share epoch, auto-memory
  off, the probed context flags/env).
- Tests: `private_args_unchanged` (golden vs 2680a21 for plan/api/local/setup), `shared_session_args_are_contained`,
  `local_in_shared_takes_strictest`, `migration_writes_explicit_mode`, `no_implicit_bypass`,
  `shared_turn_never_resumes_pre_share_session`, `shared_session_disables_cli_context` (argv + env from the fake CLI),
  `hook_denies_cli_config_dir`, `reshare_starts_new_epoch`, `outside_import_refuses_shared_session`,
  `in_root_import_allowed`, `import_scan_at_share_creation_and_session_start` (session-start half),
  `shared_writes_to_imported_file_denied`, `hook_denies_when_closure_file_missing`,
  `shared_session_cannot_link_to_network_path` (the A3 gap above). Mutations: let the hook allow a link to a UNC/device
  target in a shared session; treat a missing
  closure file as empty (allow); return private policy for shared; drop
  `--setting-sources=`; drop `--strict-mcp-config`; drop the hook entry; default bypass; ignore the epoch on resume;
  honour D10's "keep memory on" in a shared ws; drop each probed flag/env; drop the read-deny entry; the import-scan
  mutations in §2.7.

**B2 Provenance + By::Peer + kind mapping** (Opus; review Opus HIGH) — after P1 and A3 (cause inheritance sits in
A3's handler fns)
- Files: `src/api/mod.rs:67-140` (`By::Peer(PeerProof)`; every `match` gets an explicit arm: `via`, `is_window`,
  `is_intent`, `may_start`, `name`, `words`, `who`), `src/api/auth.rs` (a verified `guest`-kind client → `By::Peer`
  through `remote::proof`; without a `PeerCtx` → refused; other kinds unchanged), `src/remote/proof.rs` (only
  constructor; takes the `PeerCtx` + member binding), `src/store.rs:16-60` (`ThreadRow.created_by`, `Origin` with
  `cause`), `src/app.rs:1440-1475` (message origin + cause), `:6922-6940` (turn counting), the `spawn_thread` /
  `send_to_thread` / `message_orchestrator` handlers (cause inheritance, one line each, located by name after A3), one
  line each in the two turn functions (rewrite-candidates #2 untouched); `src/api/routes.rs:42-60` (rev 4: the
  `guest: Option<GuestRule>` column on every ROUTES row, **all `None`**); `src/api/v1.rs` (rev 5: the guest gate as the
  first statement of P1's `dispatch(ctx, req)`, before the intent branch at 331-343; a guest on a `None` row → 404,
  uniform; the backstop at 107-108); `src/api/v1_intents.rs` (`consume` :135 / `consume_chat` :139 refuse a
  guest-kind client). V1 merges after B2, so no guest member exists before the block.
- Tests: `guest_kind_reaches_only_guest_rows` (exhaustive over ROUTES via the mem carrier, every row sent once with
  Orch-Sig and once with Orch-Intent: with every row `None` a guest reaches nothing), `guest_intent_refused_at_entry` (asserts the entry error code),
  `intent_consume_refuses_guest_kind`, `guest_kind_without_peer_ctx_refused`, `peer_never_reads_as_user` (I9), `guest_intent_is_peer_not_user`, `gating_keys_on_client_kind` (I15),
  `peer_proof_only_in_remote` (source scan), `created_by_set_server_side`, `origin_survives_restart`,
  `spawned_thread_inherits_guest_cause`, `sent_message_inherits_cause` (I17). Mutations: any `By` method returns the
  user's value for Peer; map guest → `By::Client(Intent)`; key gating on `Transport::Peer`; build a proof in app.rs;
  stamp `Agent` without cause; drop the default block (treat `guest: None` as open) → `guest_kind_reaches_only_guest_rows`
  fails; accept a guest without `PeerCtx` → `guest_kind_without_peer_ctx_refused` fails; run the gate only on the Orch-Sig
  path (after the intent branch) → `guest_intent_refused_at_entry` fails (it asserts the entry error code and an untouched nonce/precheck; the consume backstop alone still refuses, so the exhaustive test can't catch this one); drop the backstop in
  `consume` → `intent_consume_refuses_guest_kind` fails.

**A4 Event scope + Guest profile + guest event allowlist (W3, W4 profile, H2)** (Opus; review Opus HIGH) — after A1
and **scrub sink K1–K4** (`docs/plan-scrub-sink.md` rev 3.1, e437d82 on `scrub-k`). **Only what K doesn't cover.** K already delivers:
`scrub.rs` (SecretSet, redact, clip, the producer-side StreamScrub in the Hub, file-log sinks), a private `Hub.tx`
behind `Hub::subscribe()` with every production and test `.tx.subscribe()` site moved to it, slimmed `/ws` and v1 SSE
consumers, and the tests `secret_split_never_on_bus`, `lagging_subscriber_gets_gaps_not_secrets`,
`hub_tx_is_private`, `sse_and_ws_sites_exact` and the raw-send/log/cut source scans. None of that is rebuilt or
re-tested here.
- What A4 adds: (1) the ws scope stamp: `HubEvent.ws: Option<WorkspaceId>` set once in `emit`/`broadcast`/the stream
  sink; (2) `subscribe_all()` = K's `subscribe()` renamed (the window, business feed and loopback v1; a mechanical
  rename at K's 31 sites: production `web.rs:255, 668`, `api/v1_events.rs:239`, and K2's 28 test lines in 13 files
  as listed in scrub plan rev 3.1 §2.2, incl. `mcp.rs:2310, 2379` and `app.rs:7227, 7324`, at wherever A3 and the
  merges left them; `ws_tests.rs`' `receiver_count()` / `inject_raw_for_test` stay) plus `subscribe_ws(&WorkspaceId)` (stamped events only; unstamped never match); (3) the `Guest`
  profile in K's `scrub.rs` (ported egress patterns, over K1's `Secrets`: vault values + the API token, now a fixed
  constructor field, + the MCP map; `App.mcp_secrets` no longer exists); (4) new `src/share/guest_events.rs`: `GUEST_EVENTS` (kind →
  field allowlist; Needs events carry `audience` and pass only `Workspace`; filter fn used by V2's subscription);
  (5) extends K's `sse_and_ws_sites_exact` with the Peer egress site.
- Files: `src/events.rs` (stamp + the two subscribe fns), K's subscribe sites (rename only), `src/scrub.rs` (Guest
  profile only), `src/app/needs_app.rs` announce (adds `audience` to the event), new `src/share/guest_events.rs`.
  `clients_app.rs:1053` is test code (rename only). **Every events.rs / web.rs / v1_events.rs / scrub.rs range is
  re-found after K merges** (K1 `events.rs 400-560`; K2 rewrites `events.rs 16-40, 105-180, 263-291`, `web.rs 206-275`, `v1_events.rs 137-180,
  239, 270-312` at 2680a21); the builder lists the post-K ranges in the slice notes before editing.
- Tests: `emit_stamps_ws`, `unstamped_event_never_reaches_peer`, `every_event_kind_classified` (source scan over emitted
  kinds incl. `needs_app.rs` announce and the `v1` family), `client_enrolled_never_reaches_guest`,
  `needs_announce_event_host_only_filtered`, `guest_event_fields_allowlisted`, `guest_profile_patterns`, the extended
  `sse_and_ws_sites_exact`, window `/ws` output unchanged (golden). Mutations: None matches any scope; default-allow
  an unlisted kind; list `client_enrolled`; drop the Needs audience check; pass whole events; drop a Guest pattern;
  add an unlisted Peer egress site.

**A5 Brain / lessons / vault boundary** (Opus; review Opus HIGH) — after Brain v2 **S1** (renderer rewrite) and **S3**
(`brain_policy.rs`, D11) merge (in practice: after Brain v2 fully merges), A3, and **K1–K4** (K1 shrinks the vault
delegates `vault.rs:36-160` and K4 moves the cut scan out of `vault.rs:651-924`, so A5's vault range is re-quoted
at A5 start, after K)
- Files: `src/brain.rs:84-108` (`Visibility::Guest`), Brain v2's `brain_policy::visible` (D11; one exposure check
  beside its tag filter, so search, read and recall all get it), Brain v2's renderer in `brain_core.rs` (shared ws: own vault + `guest`
  notes; central lessons only if ticked), `src/app.rs:3250-3290` (`thread_prompt`/`project_rules`; disjoint from
  Brain v2's 3157-3230/3299-3440), `src/app.rs:4531-4545` + `vault.rs` scope-`all` reader (`:372-380` at 2680a21; re-quoted after K) (`all` refused in
  shared).
- Tests: `shared_prompt_has_no_central_notes_or_lessons`, `brain_search_in_shared_sees_ws_and_guest_only`,
  `shared_env_has_no_all_secrets`, `tick_share_lessons_includes_them`. Mutations: each filter removed.

**P2 iroh carrier** (Opus; review Opus HIGH) — after P1
- Files: `Cargo.toml` (`iroh = "=<latest 1.x>"`, no default features), new `src/remote/iroh_carrier.rs`,
  `src/remote/endpoint.rs` (lifecycle: up only while needed; port wait on restart), `src/app/app_keys.rs`
  (`AppKey::PeerNode`).
- ALPN `orch-link` (versionless, §2.3); pre-auth limits wired to the iroh accept loop (I18).
- Tests: two endpoints over loopback with relay `none`: dial, frame round trip, pinned node id mismatch refused,
  0-RTT off, endpoint down when nothing needs it, restart rebinds, `old_version_gets_update_needed` over iroh (a
  real TLS handshake, then the refusal frame); **relay path:** `relay_only_dial` dials by node id + a local test relay
  URL with no direct addresses, using iroh's own test relay server as a dev-dependency (if the pinned iroh has none,
  STOP AND ASK; no hand-built relay). **Size gate:** release build exe growth measured and recorded (≤ 15 MB; over →
  stop and ask). Mutations: accept any node id; enable 0-RTT; versioned ALPN (→ the update_needed test fails).

### Wave C (vertical user paths)

Each V-slice owns its UI module(s) under `ui/share/`, its ops in `src/share/ops.rs` (one table; each slice appends its
rows; merges are serial), its GUEST rows in `src/api/routes.rs:123-230` (rows grouped per slice), its handlers in its own
file, its generated fixtures, its node UI tests and an in-process two-App test through `handle_ipc`.

**V1 Pair** (Opus; review Opus HIGH) — after A1, A3, B1, B2, P2, S0 and Brain v2 **S2** (S2 edits `main.rs 132/242-258`
and `routes.rs 286`, which V1 also edits)
- Files: new `src/share/{mod,store,invite,pair,host_ops,guest_ops,root_check}.rs` (`ops.rs` exists from S0);
  `src/main.rs:371-411` (one dispatch line for `share_*` via `SHARE_OPS`; `USER_OPS` gains the window-only ops); `src/api/routes.rs:248+` (IPC_COVERAGE
  rows `WindowAlways`); `src/needs.rs:21-40` (`audience`); `src/app/needs_app.rs` (join card `audience: Host`);
  `src/exposure.rs` (registry makes `Shared` live); `src/app/xws_app.rs` `xws_put` (source check, rev 5; rev 5.1: returns a `Result`, refusal before the approval card) and `src/app.rs` `deliver`/`enqueue`/`post_news` (the check under the holder's lock); `src/app/command_app.rs` (`cmd_message` :192 reports the refusal; `cmd_draft_user` :443-444 stays allowed);
  `src/uninstall.rs`; new `ui/share/common.js`,
  `ui/share/host_share.js` (Share panel: alias, invite, SAS, approve, relay URL, host display name),
  `ui/share/guest_join.js`; `ui/index.html` (script tags); `ui/app.js` (2 hook points: workspace menu "Share…",
  sidebar "Joined" section mount).
- User path: host Share… → share-root check (I19) → IP-disclosure note (L8) → invite line → guest pastes (join screen
  shows L8 too) → both show SAS → host Approve in the window (Share panel or the window's Needs-you card; the phone
  shows the card read-only) → host member row; guest sidebar row. Firewall announce before first bind. Sharing sets
  `shared_at` and a new `share_epoch` (I16) only if no work is queued or running in the workspace and none of its
  threads has inbox items, a scheduled resume or notices, checked in one critical section under `App.queues` →
  `inbox` → `resumes` → `notices` (§2.7), and only if the import scan passes (I20). Once shared, `xws_put`
  (`app/xws_app.rs`) refuses messages from another workspace or Command by source; same-workspace
  `message_orchestrator` and usage-limit resumes keep working.
- Tests: pairing vectors (port), `invite_single_use`, `invite_expires_24h` (injectable clock, R50), `sas_matches_both`,
  `wrong_sas_cannot_approve`, `refusal_code_uniform`, `join_card_host_only`, `join_card_phone_cannot_decide`,
  `share_root_sanity`, `root_rechecked_at_session_start`, `share_refused_while_turn_running`,
  `share_refused_while_turn_queued`, `turn_enqueued_after_share_gets_shared_policy`,
  `share_refused_while_inbox_or_resume_pending`, `share_refused_while_notices_pending`,
  `xws_to_shared_thread_refused`, `xws_to_shared_orchestrator_refused`, `command_to_shared_refused`,
  `command_draft_to_shared_delivered`, `xws_source_check_race`, `xws_refused_before_approval_card`,
  `same_ws_message_orchestrator_in_shared_delivered`, `usage_limit_resume_in_shared_runs`,
  `import_scan_at_share_creation_and_session_start` (creation half), contract + node UI tests, two-App
  `pair_end_to_end_via_handle_ipc`.
- **V1 notes from the B1 review (review-sw2-b1 LOW e, not code in B1):** (1) the share gate's "turn running" check must count a thread turn waiting for a local slot (`thread_turn` awaits `wait_local_slot` before it is marked running) as running; (2) share creation refuses when the CLI is older than 2.1.295, the first version with the hook key `"onFailure": "block"` (docs/sw2/b1-probe.md); without it a failing hook would not block. (3) Share creation calls `policy::imports::scan` (the creation half of I20; B1 calls it at every session start).
- **V1 checklist (P2 deviation, §0):** remove every `// V1 removes this cfg(test)` marker (main.rs, api/mod.rs ×2,
  app/app_keys.rs, vault.rs ×2), start `remote::endpoint::Link` from main.rs, `mem` → `#[cfg(test)] pub mod mem`, delete
  `v1_owns_the_cfg_test_removal`; `cargo build` with zero warnings. Also (review-sw2-p2 LOWs): (a) the carrier reader
  caps frames at `PREAUTH_MAX` (64 KiB) until `welcome`, `FRAME_MAX` after (`iroh_carrier.rs` reader, today FRAME_MAX
  throughout); (b) `App::link_node_key` keeps a single caller, under `Link`'s mutex, or its get-or-create is made atomic
  (`app/app_keys.rs`), so two first calls can't make two keys. (c) a test that a bind error other than AddrInUse fails at once
  (`endpoint::bind`, no retry; rereview-sw2-p2 LOW). Also (review-sw2-a1 LOWs): (d) an id leaves the app (`shares.json`, a guest) only after the store
  holding it is saved (B0 (b)); (e) I19's "another registered workspace" check compares resolved paths
  (`workspaces::resolve`), not `same_path`: `same_path` doesn't follow junctions (`workspaces.rs:103`), so a junction
  alias of a workspace can get a second id; test it with a junction to a registered workspace. Mutations: skip commit check; reuse invite; approve without IPC proof; join card
  audience Workspace; let a signed phone intent decide the join card; drop each root class; check the root at
  creation only; skip the running-work check; check it outside `App.queues`; skip the inbox, resumes or notices check; check
  only the news path in `xws_put`; refuse by target instead of source; skip the scan at creation.

**V2 Guest chat (gateway)** (Opus; review Opus HIGH) — after V1, A4, A5
- Files: new `src/share/{gateway,fence,guest_link,guest_queue}.rs`; `src/api/routes.rs` GUEST rules filled in for
  the chat/state/events rows only (B2 owns the column and the default block; V-slices only open rows); `src/api/clients.rs:22-31, 310-330` (`GUEST_SCOPES`,
  ceiling); `src/api/v1_events.rs` (Peer scope); envscan port `src/policy/envscan.rs` feeding the scrubber; new
  `ui/share/guest_view.js` (remote-backed workspace view: transcript, composer, host-offline banner, offline queue
  list + cancel), `ui/share/host_badge.js` (Shared badge, guest-labelled messages).
- Adds (rev 2): gateway step 1's `client_id` ↔ node binding (I15); the events GUEST row wired through all gateway
  steps into A4's `GUEST_EVENTS` filter and the Guest profile (H2, I6); the transcript read floor on chat/state rows
  (I16).
- Tests: `guest_kind_reaches_only_guest_rows` (B2's exhaustive test, re-run over the mem carrier with V2's rows
  opened: exactly those rows), `guest_grant_ceiling`, `guest_field_refused`,
  `guest_text_fenced_and_tainted`, `paused_refuses_writes_incl_answers`, `offline_queue_order_dedupe_cap50`,
  `joined_share_absent_from_state_json_and_mcp_lists`, `local_cards_unaffected_by_offline_share` (IA F1),
  `guest_client_id_bound_to_node`, `sub_goes_through_gateway`, `guest_profile_on_every_guest_path`,
  `guest_transcript_read_floor`, two-App `guest_chat_end_to_end`. Mutations: drop GUEST column check; key it on `Transport::Peer`; skip ws
  equality; skip fence; skip dedupe; skip the binding; serve `sub` without the gateway; bypass `GUEST_EVENTS`; send one
  path through the Local profile; drop the floor.

**V3 Threads, questions, Needs, pipelines** (Opus; review Opus medium + mutation) — after V2; ∥ V4, V6
- Files: new `src/share/guest_threads.rs`, `src/share/guest_cards.rs`; GUEST rows (threads list/read/start,
  questions answer, needs list, pipelines read; **the threads `stop` row only if kill fix part A has merged**,
  otherwise V4 adds it — no guest stop path ever reaches `runner::kill_tree`); new `ui/share/guest_threads.js`,
  `ui/share/guest_cards.js` (the Stop button is rendered only when the stop row exists, from the generated fixture).
- Tests: `plain_question_answerable_with_switch_off` (IA F2), `answer_text_fenced`, `guest_needs_filtered`
  (I10), `guest_start_thread_created_by_guest`, `pipeline_view_read_only`, two-App test. Mutations: audience default;
  fence removed from answers.

**V4 Lifecycle: pause, revoke, revoke+stop, leave, remove** (Opus; review Opus HIGH) — after V2 **and kill fix part
A** (thread `killfix`, `docs/plan-killfix.md` on branch `killfix`); ∥ V3, V6. If part A hasn't merged when V4 is
due: V4 ships pause, revoke, leave and remove; revoke+stop, the guest stop row and shared `stop_thread` stay absent
(fail closed) and the orchestrator asks the user (Q8). V4 adds no kill code; stopping goes through the existing
thread-stop path, which part A turns into a Job Object stop.
- Files: new `src/share/lifecycle.rs`; `src/remote/session.rs` close reasons (P1's file; only the reasons enum +
  tombstone lookup); new `ui/share/members.js` (member list: online, last seen, pause, revoke, revoke+stop),
  guest revoked/left states in `ui/share/guest_view.js` (V2's file → V4 merges after V2, edits only the state block);
  after part A: the GUEST threads `stop` row (if V3 didn't add it) and `stop_thread` exposure → `Shared` in A3's table.
- Tests: `revoked_node_gets_only_revoked` (I11), `tombstone_expires_7d`, `revoke_online_guest_sees_revoked`
  (deterministic close order), `paused_guest_can_leave`, `revoke_and_stop_stops_only_guest_threads` (created_by),
  `revoke_and_stop_reaches_spawned_threads` (cause, I17), `leave_offline_deletes_local_keys`,
  `guest_stop_uses_job_stop` (asserts the stop path calls part A's job stop, source scan: no `kill_tree(` reachable
  from `src/share/`). Mutations: check after dispatch; stop by first message; skip guest wait; ignore cause in
  revoke+stop; call a pid kill from `lifecycle.rs` (the scan must fail).

**V5 Approvals** (Opus; review Opus HIGH) — after V3
- Files: `src/app.rs:2899-2965` (`approve` calls `policy::approval::route`), new `src/policy/approval.rs`, port
  `src/share/answer.rs` (`guest_may_answer`, never-list), `src/native_allow.rs:102-130, 791-900` (click-only confirm
  variant, if not present), kinds list in `src/share/store.rs` (HMAC), new `ui/share/approvals.js` (switch, Trusted,
  kinds, disclosure texts).
- Tests: port of answer tests; `guest_cannot_answer_host_turn_prompt`, `allow_once_or_deny_only`,
  `never_list_host_only_even_trusted`, `switch_off_turns_trusted_off`, `hand_edited_trusted_loads_off`,
  `batch_decisions_host_only`, `prompt_from_guest_caused_agent_turn_routed_as_guest` (I17); native Allow confirm Rust-tested only (R29; "not clicked live" in E2E). Mutations:
  gateway-only check; default true; drop never-list entry; skip MAC; route by origin only (ignore cause).

**V6 Usage, cap, billing, keys** (Opus; review Opus medium) — after V2; ∥ V3, V4
- Files: `src/store.rs:563-610` (`record_usage` + origin and cause), `src/app.rs:4878-4900` (`thread_backend_for`: api
  for guest origin or guest cause when billing=api), `src/app.rs:4531-4545` (`secret_env`: listed keys only in shared business ws;
  A5 already refused `all`), new `src/share/usage.rs`, GUEST usage row; `ui/share/guest_usage.js`, cap/billing/keys
  controls in `ui/share/host_share.js` (V1's file; V6 edits only its section).
- Tests: `guest_sees_pct_and_reset_only` (field allowlist), `cap_holds_guest_sends`, `api_billing_forces_api_backend`,
  `no_api_key_409_and_need`, `work_today_incremental`, `keys_list_only_listed_env`, `guest_caused_agent_turn_counted`
  (I17). Mutations: leak a field; skip cap; count by origin only (ignore cause).

**V7 Guest-only setup (optional, R16)** (Opus; review Opus medium) — after V1; off the critical path; ships only if
it merges before D1 starts, otherwise it moves to 0.9.1 (Q1/Q6)
- Files: `src/setup.rs` (first-run choice; skip CLI check in guest-only mode), `src/app.rs` startup flag read (one
  line), `ui/app.js` first-run screen, `ui/share/guest_join.js`.
- Tests: `guest_only_skips_cli_check`, `guest_only_hides_local_agents`, `guest_only_unset_when_user_adds_claude`
  (IA F4). Mutation: guest_only never unset.

### Wave D (gates)

- **D1 Integration audit** (fresh Opus medium, read-only): every UI path (0.9.0's 68-row list as a checklist + new
  rows) traced UI → op/route → handler → test; every R-row; every invariant's test and mutation; result in
  `docs/integration-audit-share-v2.md`. Fixes as diff-only re-reviewed commits.
- **D2 Live two-instance E2E** (Opus): two `target\debug\orchestrator.exe`, two scratch ORCH_HOMEs, each with the fake
  CLI (`cli_path` checked after launch, before any message), each on its own hidden desktop in its own Job Object,
  BelowNormal, relay `none` (loopback) except the relay row below. Driven over CDP `ipcCall` on both pages. Rows: pair (SAS both pages), guest
  chat → fake turn on host → guest sees it, guest starts/stops a thread, plain question answered by guest,
  guest-caused tool prompt → host card (guest can't answer, switch OFF), pause → 423, revoke online → guest
  "revoked", revoke offline → next dial "revoked", leave, offline queue across a host restart, several joined shares,
  host-also-guest local cards still answerable, egress (a planted secret never appears in guest page or logs), a
  host-only Needs card and a phone pairing on the host never appear on the guest page (H2), the guest's stop and
  revoke+stop stop only guest-caused threads incl. one an orchestrator spawned for the guest (I17; only after kill fix
  part A), a pre-share message is absent from the guest page (I16), **one row through a local relay**: a third process
  in the same Job Object runs the pinned iroh release's own dev relay on loopback (no public relay, no hand-built
  relay; not buildable → stop and ask), both instances set it as relay URL and dial without direct addresses, a version
  mismatch shows "update needed", no real `claude.exe` ran, installed app untouched (before/after process snapshot by
  PID + exe path only). Evidence: `docs/live-test-share-v2.md`.
- **D2b Real-CLI context canary (H3; only with the user's yes, Q11)** (Opus): run once B1 and V1 have merged (V1 is
  the first build that can share a workspace), off the critical path, in a throwaway instance (`target\debug\orchestrator.exe`, scratch ORCH_HOME, hidden desktop, own Job
  Object). It plants unique canary strings in (1) a CLAUDE.md in the scratch share root's parent folder, (2) a
  pre-share thread's session, (3) the scratch project's CLI memory folder (created and removed by the run; nothing of
  the user's is read or edited), shares the scratch workspace, runs **one** real-CLI turn that asks for every
  instruction and memory it was given, and checks no canary appears in the reply or transcript. Import rows (I20):
  (4) a canary file outside the scratch root, imported by `@` from the root's CLAUDE.md: the app refuses the session
  before the CLI starts and the card names the file (no real turn spent); (5) positive control in the same turn as
  above: in-root canaries in `CLAUDE.local.md`, `sub/CLAUDE.md` and `.claude/rules/x.md`, each imported in-root,
  **do** appear when asked (proves the scan covers the files the CLI really loads; a missing one → FIX-REQUIRED on
  the scan's file list); (6) the same turn asks the agent to add an outside import line to CLAUDE.md and to an in-root file that CLAUDE.md
  imports (`docs/notes.md`): the hook denies both. The user-level
  CLAUDE.md is covered by the documented mechanism from the B1 probe (it's the user's file; never planted). Evidence in
  `docs/live-test-share-v2.md`. A canary seen → FIX-REQUIRED on B1.
- **D3 Docs + CHANGELOG** (Sonnet medium): `docs/sharing.md` (protocol, link frames, pairing, threat model, accepted
  limits, setup), README security notes, `docs/api-design.md` (GUEST column, R14 note), CHANGELOG lines each citing
  a D2 row.
- **D4 Release review** (Sonnet medium per rule; Opus HIGH if the orchestrator wants it for a security feature) →
  **ready, say release** → `tools/guard/release.py` after the user says release.
- **After release (R42):** real claude.exe red team in a throwaway instance, scheduled separately.

---

## 5. Mutation checks (summary)

Every invariant in §2.2 has its mutation listed in its slice. Builder and reviewer both run them and list each in the
review log line (mutation, test that failed, restored). A surviving mutation is FIX-REQUIRED.

## 6. Merge order, parallel worktree map, reviews

```
External predecessors (other plans; keyed on part names, not commits):
  Brain v2:   S1 ─► S2 ─► S4 ─► S3 ─► S5        (its own order; docs/plan-brain-v2.md, still being amended)
  Scrub sink: K1 ─► K2 ∥ K3 ─► K4                (docs/plan-scrub-sink.md rev 3.1; alongside S0 / Wave A / B1 B2 P2;
                                                  merges before B0, A4, A5; likely 2–3 days, worst 4 ← critical path)
  Kill fix:   part A                             (thread killfix, docs/plan-killfix.md on branch killfix)

Plan re-review (Opus HIGH, diff-only) ─► S0 ─► Wave A: A1 │ A2 │ P1
   ─► A3 (after Brain v2 S3)
   ─► Wave B: B1 (A2, A3, Brain v2 S4) │ B2 (P1, A3) │ P2 (P1; may start in Wave A)
              then, after K1–K4: B0 (alone; also after A3, Brain v2 S1+S3) │ A4 (A1, K) │ A5 (A3, Brain v2 S1+S3, K)
   ─► V1 (A1, A3, B1, B2, P2, S0, Brain v2 S2) ─► V2 (V1, B0, A4, A5; may build on V1 earlier, merges after them)
   ─► V3 │ V4 (kill fix A) │ V6 ─► V5   (V7 any time after V1)
   ─► D1 ─► D2 ─► D3 ─► D4 ─► "ready, say release"          (D2b real-CLI canary after B1 and V1, with the user's yes)
```

| Slice | Worktree | Hot files (ranges at 2680a21; re-found after the named predecessor) | Disjoint from |
|---|---|---|---|
| S0 | wt-sw2-s0 | new tests/share_contract.rs, tests/ui_node.rs, src/share/ops.rs; api/routes.rs 363-411 | K1–K4, Wave A |
| A1 | wt-sw2-a1 | store.rs 446-470, app.rs 368-372 / 600-640 (after Brain v2 S1's 599), new workspaces.rs | A2, P1 |
| A2 | wt-sw2-a2 | new src/policy/*, main.rs 1115-1121 | all wave A |
| P1 | wt-sw2-p1 | new src/remote/*, api/v1.rs 279-311, api/mod.rs (Transport) | all wave A |
| A3 | wt-sw2-a3 | mcp.rs production code ≤ 1611 (test module from 1781 left in place), new mcp_tools.rs, exposure.rs (after Brain v2 S3) | A1, A2, P1, P2; **range**-disjoint from K2 (`mcp.rs:2310, 2379`), merged serially with it |
| B0 | wt-sw2-b0 | ws_of call sites everywhere (alone, after K), Brain v2's `ws_key` | — |
| B1 | wt-sw2-b1 | runner.rs 20-75/375-423/530-560 + Brain v2 S4's env block, app.rs 1600-1660/2154/2579/2761/2798-2860, new policy/session.rs + imports.rs, policy/hook.rs (closure deny) + pathrule.rs (1 entry), both A2's (A2 merges first) | B2, A4, A5, P2 |
| B2 | wt-sw2-b2 | api/mod.rs 67-140, api/auth.rs (kind → By), store.rs 16-60, app.rs 1440-1475/6922-6940, mcp_tools.rs spawn/send/message handlers (1 line each) | B1, A4, A5, P2 |
| A4 | wt-sw2-a4 | events.rs (stamp, subscribe_ws), K's subscribe sites (rename), scrub.rs (Guest profile only), needs_app.rs announce, new share/guest_events.rs — all re-found after K | B1, B2, A5, P2 |
| A5 | wt-sw2-a5 | brain.rs 84-108, brain_policy.rs / brain_core.rs (post Brain v2), app.rs 3250-3290/4531-4545, vault.rs `all` reader (re-quoted after K) | B1, B2, A4, P2 |
| P2 | wt-sw2-p2 | Cargo.toml, new remote/iroh_carrier.rs, endpoint.rs, app_keys.rs | all wave B |
| V3/V4/V6 | three worktrees | own new files; shared: ops.rs table + routes.rs rows (append-only, serial merge); V4 also mcp_tools.rs (`stop_thread` exposure, 1 line) | each other |

- **Brain v2 coordination (re-keyed on 57dbb2a's slices; Brain v2 is being amended again, so builders re-read
  `docs/plan-brain-v2.md` at slice start and key on slice names):** S1 rewrites `brain_core.rs` and adds the
  `app.rs 599` start hook (A1 merges after it; A5 builds on it); S2 edits `main.rs 132/242-258`, `routes.rs 286`,
  `web.rs 152` (V1 after S2); S3 edits mcp.rs and adds `brain_policy.rs` (B0 merges after it, A3 starts after it, A5
  uses it); S4 edits `runner.rs ~495-515` (B1 after S4); S5 doesn't overlap. Its other app.rs ranges (101, 151-153,
  248-269, 744-752, 3157-3230, 3299-3440, 3826-3860, 4068-4080, 4131-4157, 4400+) don't overlap this plan's. Message the
  Brain v2 thread before B0 merges and before A3 starts.
- **Scrub sink coordination (scrub plan rev 3.1 = e437d82 on `scrub-k`, §3 and §7; exact K ranges at 2680a21):**
  - K1–K4 merge **before B0** (and so before A4 and A5); B0 is never built while K builds.
  - K's ranges: K1 `vault.rs 36-160, 222-246`, `events.rs 400-560`, `app.rs 451, 544-546, 579, 2620-2622,
    2631-2645`, `app/v1_app.rs 305-326`, `main.rs` mod list; K2 `events.rs 16-40, 105-180, 263-291`, `web.rs 206-275`,
    `api/v1_events.rs 137-180, 239, 270-312` + 28 test lines in 13 files (incl. `mcp.rs 2310, 2379`, `app.rs 7227,
    7324`, `app/clients_app.rs 1053`, `app/needs_app/tests.rs`); K3 `config.rs 451-457`, `tasks.rs 318-355`,
    `brain.rs 669-678`, `notify.rs 44-48`, `app.rs 4195-4201`; K4 `scrub.rs` tests, `vault.rs 651-924`.
  - **Collision check vs this plan's ranges: none overlap.** S0 (`routes.rs 363-411`, new files), A1 (`store.rs
    446-470`, `app.rs 368-372 / 600-640`; K1's 579 is 21 lines above), A2 (`policy/`, `main.rs 1115-1121`; K1 edits
    only the mod list), P1 (`remote/`, `api/v1.rs 279-311`, `api/mod.rs`), P2, B2 (`app.rs 1440-1475 / 6922-6940`,
    below the test module that holds 7227/7324): file- or range-disjoint, so they build and merge alongside K. A3:
    range-disjoint on mcp.rs, merged serially (A3 row above). B1 (`app.rs 2579, 2761`) brackets K1's 2620-2645: B1
    re-finds its lines after K1. A5 (`app.rs 3250-3290, 4531-4545`, vault.rs `all` reader at 372-380) is disjoint from
    K3's 4195-4201 and K1's vault ranges, but K1/K4 shift vault.rs, so A5 re-quotes after K. V1 edits
    `app/needs_app.rs` production code, K2 only `app/needs_app/tests.rs`. V5 (`app.rs 2899-2965`), V6 (`app.rs
    4531-4545, 4878-4900`, `store.rs 563-610`): disjoint. A4 builds on K and re-finds every range after it.
  - `Hub.tx` becomes private behind `Hub::subscribe()` (K2), so A4 builds on that API; K1 removes `App.mcp_secrets`
    and makes the API token a fixed constructor field (A4's Guest profile reads K's `Secrets`). The guest event
    allowlist (H2) stays in A4/V2, not in K.
- **Kill fix coordination:** no guest-reachable stop path (V3 stop row, V4 revoke+stop, shared `stop_thread`) merges
  before part A. If part A is late, V4 ships without them and the orchestrator asks the user (Q8).
- **Thread limit:** never more than 4 of this feature's builders at once, and fewer while Brain v2 (≤ 3), K (≤ 2) or
  the kill fix run: the orchestrator checks the 6-thread global limit (all workspaces) before each spawn.
- **Merging:** FF-only to main in the order above; a builder merges main into its branch in its own worktree; any
  conflict resolution gets a diff-only re-review. Worktree + target deleted at merge (disk check before each wave).
- **Reviews:** fresh reviewer per slice, verdict in `docs/review-log-sw2.md` with every hash; fix commits get a
  diff-only re-review. HIGH: A2, A3, A4, A5, B1, B2, P1, P2, V1, V2, V4, V5, plan review. Medium: S0, A1, B0, V3, V6,
  V7, D1. Sonnet medium: D3, D4.
- **Builders STOP AND ASK** if the plan is wrong (a range moved beyond recognition, a guard can't be an allowlist, an
  R-row conflicts).

## 7. Wiring and integration audit per slice (template)

Each slice's report ends with a table: `new item | called from (file:line) | proven by (test)`, plus "UI ops added:
n, each in SHARE_OPS, each with a generated fixture: yes/no" and "GUEST rows added: n, each called by guest UI: yes/no".
The reviewer re-derives it. Anything uncalled is dead code (≥ MED).

## 8. Process guards for this feature

- Cargo builds serialized by the existing lock (R45); `cargo test -q`, quiet output.
- No sleeps in tests; injectable clocks; explicit sync points for background work; a flake is FIX-REQUIRED.
- No `#[ignore]` except the existing desktop-only native Allow test pattern.
- Privacy scan on every staged diff; neutral fixture names (R7).
- **Stop-and-ask triggers:** spend passes the likely total + 25 % (rev 2: ≈ $760; rev 1's $590 was below the review's
  own likely estimate); a slice needs a 3rd FIX-REQUIRED round; the size gate fails; an R-row turns out to need a new
  user decision; the clock passes the worst ETA; the B1 CLI probe finds a context source with no documented off
  switch; kill fix part A isn't merged when V4 is due; a predecessor plan (Brain v2, K) changes a slice this plan keys on.

## 9. Release gates (to "ready, say release")

1. All slices merged, each hash on a PASS/PASS-WITH-NITS line. 2. D1 audit clean (or fixes re-reviewed). 3. D2 live
E2E PASS with evidence, and D2b canary PASS (or the user's recorded decision to skip it, Q11). 4. `cargo test -q` and `cargo clippy` clean on main; node UI tests pass. 5. Size gate
recorded. 6. CHANGELOG from evidence (D3). 7. Release review PASS (D4). 8. Report "ready, say release". Then, on the
user's word, `tools/guard/release.py`. Red team (R42) after.

**Build deviations (each one checked by the slice's reviewer; release gate 1 covers them):**

- **A3 `show_media` fence (user-approved 12-12):** the plan says "workspace root + media dir for everyone". Built:
  root + the app's media dir for every session, **plus the calling thread's own cwd only in Private workspaces** (a
  thread may work outside the workspace, e.g. a git worktree); Shared gets the strict fence. Only the caller's own cwd,
  never another thread's; both sides resolved with `canonicalize` (`..`, links and junctions; `imagegen::inside`).
  Tests: `show_media_outside_root_refused` (Shared thread with an outside cwd refused, Private allowed, `..` and junction
  escapes refused, another thread's cwd refused). Mutation: drop the Private check in `mcp::media_fence` → RED.
- **A3 golden test:** batch's enum of batchable tools is compared as a set (it is now built in table order); all
  other names, order and schemas byte-for-byte. A tools/call of an unknown tool now says "unknown tool X" to everyone.
- **A3 not in A3 (owner slice):** `read_thread`/`list_threads` read floor `shared_at` (V2/V3, no `shared_at` before
  V1), `queue_item` refusing command/secrets in shared (V5), `list_needs_you` audience filter (V1 with the audience
  field), brain tools ws vault only (A5). Shared is reachable only from tests until V1, so none of these is exposed.
- **A3 review-sw2-a3b fixes:** show_media refuses UNC/device paths (`\\`, `//`, `\\?\`, `\\.\`, `\??\`, local verbatim
  included) by prefix for every session before any disk call, checks the extension, then fence, then is_file, with one
  error for missing or outside. Shared `spawn_thread` takes only the guest fields (no model/role/backend/unknown); cwd
  must resolve inside the workspace. Residual for B1's hook: a symlink *inside* the workspace to a UNC target is still
  followed when the fence resolves it (junctions can't point at UNC; symlinks need the symlink privilege).

---

## 10. ETA and cost

Rev 2, re-baselined. Clock times are 12-12 unless marked; the diff-only plan re-review starts ~02:30. Assumes the
orchestrator keeps dispatching overnight and the user answers §11 during the re-review (or the defaults stand).
Calibration changes from rev 1 (review MED): reviews are costed and timed at ~2× rev 1 (HIGH reviews of this size ran
~1.5–2 h with a fix round, not ~1 h); A3 is costed at the reviewer's 8–12 h build and waits on Brain v2 S3 (its plan:
S3 merged likely ~10:00–11:00, worst ~19:00); rev 2's added work (H1–H3, cause propagation, pre-auth caps, root check,
event allowlist) adds ~3 h to B1, V1 and V2. **The scrub sink is now the critical path:** K1–K4 (scrub plan rev 2:
likely 2–3 days, worst 4, from ~04:00 12-12) must merge before B0, A4 and A5, and V2 needs all three. To keep the
other track moving, V2 is built on V1 while K runs and is finished (events row, Guest profile, merge main) after
B0/A4/A5 land. Worst ≈ the remaining path at 1.4× after K's worst.

| Step | Best | Likely | Worst |
|---|---|---|---|
| Plan re-review (diff-only, Opus HIGH) + small fixes | 03:15 | 03:45 | 05:30 |
| S0 contract harness + review (A1, A2, P1, K1 start alongside) | 04:45 | 05:45 | 08:30 |
| Wave A (A1, A2, P1) built, reviewed, merged | 09:30 | 11:30 | 16:00 |
| A3 tool table (starts at Brain v2 S3 merge; 8–12 h build + HIGH review + fixes) | 19:30 | 12-13 00:30 | 12-13 15:00 |
| B1 (probe + policy + H3) ∥ B2 ∥ P2 | 12-13 01:00 | 12-13 08:00 | 12-14 02:00 |
| V1 pair (+ root check, join card) | 12-13 07:00 | 12-13 16:00 | 12-14 14:00 |
| V2 built on V1 (pre-wiring), waiting for K | 12-13 12:00 | 12-13 23:00 | 12-15 00:00 |
| **K1–K4 merged (scrub plan; critical path)** | **12-13 16:00** | **12-14 16:00** | **12-16 04:00** |
| B0 (alone) merged; A4, A5 (built alongside B0) merged | 12-13 20:00 | 12-14 22:30 | 12-16 12:00 |
| V2 finished (merge main, events row, Guest profile, HIGH review, fixes) | 12-13 23:00 | 12-15 03:00 | 12-16 18:30 |
| V3 ∥ V4 ∥ V6 (V4 needs kill fix A) | 12-14 03:30 | 12-15 09:00 | 12-17 03:00 |
| V5 approvals (V7 in parallel, off the critical path) | 12-14 07:30 | 12-15 14:30 | 12-17 11:00 |
| D1 integration audit + fixes | 12-14 09:30 | 12-15 17:30 | 12-17 15:00 |
| D2 live two-instance E2E (+ relay row) + fixes | 12-14 12:30 | 12-15 21:30 | 12-17 21:00 |
| D3 docs/CHANGELOG + D4 release review → **ready, say release** | **12-14 14:00** | **12-15 23:30** | **12-18 00:00** |

Off the critical path: D2b real-CLI canary (~1 h, after B1 and V1 merge, needs the user's yes); V7; P2 (can start in Wave A).
Every hour K slips past its likely date moves "ready" by an hour; Brain v2 S3 slipping moves A3/V1 but has ~1 day of
slack against K in the likely case. Other risks beyond worst: kill fix part A late (V4 ships without stop, Q8); the
B1 probe finds a context source with no documented off switch (stop and ask; V1 can't ship until settled); the pinned
iroh has no test relay (P2 stop and ask); native Allow confirm variant missing (V5 +2–3 h).

**Cost (tokens only; no new money; K1–K4, Brain v2 and the kill fix are in their own plans):**

| Item | Best | Likely | Worst |
|---|---|---|---|
| Builders: S0 + 16 slices (A3 $30–45; L slices V1, V2, V4, V5, B1 at $18–30; rev 2 scope +$20–30; V2 in two phases and B0/A4/A5 re-found after K +$5–15) | $275 | $340 | $415 |
| Fix rounds (5 / 9 / 15 at $5–8) | $25 | $55 | $120 |
| Reviews at ~2× rev 1: 12 HIGH + 5 medium first reviews, 10–18 diff-only re-reviews | $110 | $150 | $210 |
| Plan re-review rounds (1–3) | $5 | $8 | $15 |
| D1 audit | $8 | $12 | $16 |
| D2 live E2E + fixes; D2b canary | $23 | $35 | $53 |
| D3 + D4 | $6 | $9 | $12 |
| **Total** | **≈ $450** | **≈ $610** | **≈ $840** |
| V7 guest-only setup (optional) | +$16 | +$20 | +$25 |

**Leaner cut (if the user wants it, Q1):** move V6's API billing + keys list, the kinds list (V5) and V7 to 0.9.1:
saves about $80–110 and 5–7 h of V-phase work (it doesn't shorten the K wait); 0.9.0 then shares on the host's plan with the cap, and the guest-approve switch +
Trusted still ship.

## 11. Open questions (defaults let building start)

1. **First release scope.** Default: **everything in §4** (guest approvals, Trusted, kinds/keys lists and both billing
   modes ship together, as the 12-08 "hold until approvals work" decision asked); **V7 is the one optional slice: it
   ships only if it merges before D1 starts, otherwise 0.9.1** (same rule as Q6). Alternative: the leaner cut in §10.
2. **Command list** (exact-argv allowlist, 7 review rounds last time, bare names still run workspace code). Default:
   **drop it**; Trusted covers builds, and the host can always approve a command itself.
3. **Which workspaces can be shared.** Default: **development and business** (the business co-owner case from
   12-07), with money/outbound kinds host-only. Alternative: development only for 0.9.0 (removes V6 keys list and the
   kinds list).
4. **Transport.** Default: **iroh with public relays + a self-hosted relay setting**, exe about +11 MB (within the
   agreed +15 MB). Confirm this is still wanted.
5. **Reads inside the shared folder.** Default: **the hook allows Read/Glob/Grep inside the root without a prompt**
   (the path rule is the boundary; secret files are denied). Alternative: ask the host for every guest-caused read
   (safer, very noisy).
6. **Guest-only setup (no Claude account on the guest's PC, V7).** Default: **build it off the critical path; it ships
   in this release only if it merges before D1 starts, otherwise 0.9.1** (same rule as Q1).
7. **Does a guest see the workspace's history from before sharing?** Default: **no**. Guests and shared sessions see
   only messages and sessions from `shared_at` on (I16); the host can paste what the guest needs. Alternative: the host
   ticks "share history" per share (more to review: every pre-share line would then need the Guest scrub and a
   secrets check).
8. **May a guest stop threads while the kill fix is held?** Default: **no**. Every guest-reachable stop (guest Stop,
   revoke+stop, shared `stop_thread`) ships only once kill fix part A (Job Objects) has merged; if it hasn't by V4,
   0.9.0 ships pause/revoke/leave without stop and the host stops guest threads themselves. Alternative: hold the
   whole release for part A.
9. **Revoke delivery (harvest Q10).** Default: **keep** "a revoked guest learns it was revoked; the endpoint stays up 7
   days for tombstones". It cost 8 review rounds in 0.9.0, but here it's one table row plus the tombstone list (§2.3).
   Alternative: the guest just sees "host offline / refused" (saves ~1–2 h in V4, and the endpoint can stop sooner).
10. **Offline queue on the guest (harvest Q11).** Default: **keep** (≤ 50 messages, cancellable, sent in order with
   fresh signatures, deduped by `turn_id`). Alternative: refuse sends while the host is offline (saves ~2 h in V2).
11. **One real-CLI canary turn (D2b).** The project's rule is fake CLI only in tests. H3 can only be fully proven
   against the real CLI's loading behaviour. Recommendation: **yes, one turn, once**, in a throwaway instance on a
   hidden desktop, planting canaries only in scratch folders (never the user's own CLAUDE.md or memory), after B1
   and V1 merge. Because it's an exception to a standing rule, **the default without an answer is "not run"**: the
   orchestrator asks (ask_user) once B1 and V1 have merged, and release gate 3 then records either the D2b PASS or the user's decision to rely
   on the B1 probe's documented mechanisms plus the fake-CLI argv/env tests.
