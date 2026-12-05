"use strict";

// Content pipeline board, check stages with evidence (P20), wave-4 Slice 1 (docs/pipeline-wave4-plan.md).
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, no HTML sinks.
// The app runs no check: the verdict is the agent's `check.result`; only an exact "pass"
// passes (such a stage has no cell to review). Anything else waits for the user, who
// overrides (Approve, sent by pipeDecide through pipeSend) or asks for a redo. The evidence
// file opens from the check line pipeCell already shows (through pipePreview).

const PIPE_CHECK_BADGE = { pass: "✓ pass", fail: "✗ fail", warn: "! warn" };

// The verdict as a badge: one of the known results, else "? none" (never the agent's text).
const pipeCheckBadge = (st) => {
  const r = st?.check?.result;
  return Object.hasOwn(PIPE_CHECK_BADGE, r) ? { cls: "chk-" + r, text: PIPE_CHECK_BADGE[r] } : { cls: "chk-none", text: "? none" };
};

PIPE_HOOKS.cell.push((td, { st, cell }) => {
  if (!st || cell?.kind !== "check") return;
  const b = pipeCheckBadge(st);
  const why = {
    awaiting: "check didn't pass: look at the evidence, then override or ask for a redo",
    approved: "check overridden by you",
    redo: "check: redo requested",
  }[cell.state] || "check stage: passes only on the agent's exact pass";
  const line = h("div", "pipe-chk pipe-chk-gate " + b.cls);
  line.append(h("b", null, b.text), h("span", "pipe-dim", " · " + why));
  td.append(line);
  // Approve on a failed check is an override (the app records it as one).
  if (cell.state === "awaiting") {
    const ap = td.querySelector(".pipe-decide .btn.primary");
    if (ap) { ap.textContent = "Override"; ap.title = "Approve despite the check (recorded as an override)"; }
  }
});
