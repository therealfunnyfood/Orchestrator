"use strict";

// Content pipeline board, check stages with evidence (P20), wave-4 Slice 1 (docs/pipeline-wave4-plan.md).
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, no HTML sinks.
// The app runs no check: the verdict is the agent's `check.result`; only an exact "pass"
// passes (such a stage has no cell to review). Anything else waits for the user, who
// overrides (Approve, sent by pipeDecide through pipeSend) or asks for a redo. pipeCell
// already shows the verdict and opens the evidence file (through pipePreview); this adds
// what the gate does with it, "? no result" when the agent wrote no check, and the app's
// note when the listed evidence file can't be shown.

PIPE_HOOKS.cell.push((td, { st, cell }) => {
  if (!st || cell?.kind !== "check") return;
  const why = {
    awaiting: "check didn't pass: look at the evidence, then override or ask for a redo",
    approved: "check overridden by you",
    redo: "check: redo requested",
  }[cell.state] || "check stage: passes only on the agent's exact pass";
  const line = h("div", "pipe-chk pipe-chk-gate" + (st.check ? "" : " chk-none"));
  if (!st.check) line.append(h("b", null, "? no result"), " · ");
  line.append(h("span", "pipe-dim", why));
  td.append(line);
  if (cell.evidence_problem) td.append(h("div", "pipe-warn", cell.evidence_problem));
  // Approve on a failed check is an override (the app records it as one).
  if (cell.state === "awaiting") {
    const ap = td.querySelector(".pipe-decide .btn.primary");
    if (ap) { ap.textContent = "Override"; ap.title = "Approve despite the check (recorded as an override)"; }
  }
});
