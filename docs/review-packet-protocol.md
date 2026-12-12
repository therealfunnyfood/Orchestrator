# Review packet protocol

A review packet hands a reviewer thread everything it needs in one file, and records its verdict through the app
rather than in a file the reviewer writes. Code: `src/reviews.rs` (pure parts and checked writes),
`src/app/reviews_app.rs` (wiring), tools in `src/mcp_tools.rs`. Plan: `docs/plan-agent-savings.md` §2 C.

## Flow

1. The orchestrator calls **`review_open`** with `kind` (`fresh`, `rereview` or `plan`), `range`, `worktree`, `plan`,
   `area`, `findings[]` (a re-review's prior findings), `hashes[]` (every commit covered) and an optional `log`. The
   app stores an open, unbound packet `rv-<n>` and writes `.orchestrator/reviews/rv-<n>/CONTEXT.md`.
2. It calls **`spawn_thread`** with `review=rv-<n>`. In the store lock that adds the new thread's row, the app binds
   the packet to that row (its name and creation time), refusing a packet that is unknown, of another workspace,
   already bound or closed. The role is forced: `reviewer`, or `plan-reviewer` for a plan packet. The brief starts
   with "Read .orchestrator/reviews/rv-<n>/CONTEXT.md first".
3. The reviewer reads `CONTEXT.md` (Reads / Does / Writes / Check), reviews, and calls **`review_verdict`** once with
   `id` and `verdict` (the report; its first line starts with `PASS`, `PASS-WITH-NITS` or `FIX-REQUIRED`).
4. The app records the verdict in its store and closes the packet, then writes `verdict.md` (a copy for people) and
   appends one line to the log. The orchestrator sees open packets and recent verdicts in its `[context]` block.

## Rules

- **The store is the only authority** for a packet's binding, state, verdict, findings, hashes and log. No file in a
  packet folder is ever read back: a hand-written `verdict.md` changes nothing, and the real verdict replaces it.
  There is no `packet.json`.
- **One reviewer, one verdict per packet.** Reviewers are single-turn: once the packet is closed, `review_verdict`
  refuses that thread for good. A follow-up review is a new packet and a new reviewer (`send_to_thread` to a
  closed-packet reviewer says so).
- **Who gets the tools:** `review_open` is the orchestrator's; `review_verdict` is offered only to a thread bound to a
  packet (open or closed, so its tool list never changes in a session). The handler checks the caller's row, the
  packet id and that it is open. Neither tool is offered in a shared workspace, and neither can run inside `batch`.
- **Log path:** exactly `docs/review-log-<area>.md` with `<area>` of `a-z`, `0-9` and `-`. No absolute path, drive
  letter, `..`, backslash or other file. The line is appended (every earlier byte stays).
- **Checked writes:** every path the app writes (`CONTEXT.md`, `verdict.md`, the log) is checked component by
  component from the workspace root for junctions and links, and refused if one is found. The file is then opened
  and its handle's final path must be the expected path inside the workspace before any byte is written;
  `verdict.md` is written to a temp file checked this way, then renamed over the old one. A refused write is
  reported in the tool's reply; the verdict stays recorded in the store.

## Format of `CONTEXT.md`

`# Review packet rv-<n>`, then **Reads** (range, worktree, plan and §, area, hashes, prior findings, checklist
pointer), **Does** (fresh review, diff-only re-review or plan review), **Writes** (the verdict via `review_verdict`
only, once), **Check** (first line PASS / PASS-WITH-NITS / FIX-REQUIRED, one finding per line, what wasn't reviewed,
at most 12 lines). Reading outside the packet is allowed.

## Log line

`- <date> rv-<n> <kind>: <VERDICT> on <hashes, or the range> (<area>, <thread>)`

## Notes

- Reviewer threads run as slim roles (`docs/plan-agent-savings.md` S1). `--disable-slash-commands` leaves plugins
  loaded: it turns off skills and commands, not plugin hooks or a plugin's MCP servers, so it isn't an isolation
  boundary.
- The reviewer still has Bash (for cargo and mutations in a throwaway worktree) and could write files in the
  workspace; that is why nothing it can write is trusted.
