"use strict";

// Content pipeline board, the phone's part (P6), wave-5 Slice 3 (docs/pipeline-wave5-plan.md).
// Loaded after app.js. Every manifest string is agent-written: textContent / properties only, no HTML sinks.

// "from <client name>" on a cell decided by a paired client. The decision's `source` is "window" or
// "client:<fingerprint>" (app-written, never agent text); the name comes from the clients list.
function pipePhoneChipText(source, clients) {
  if (typeof source !== "string" || !source.startsWith("client:")) return "";
  const fp = source.slice("client:".length);
  const c = (clients || []).find((x) => x && x.fingerprint === fp);
  return c && c.name ? `from ${c.name}` : "from a paired phone";
}

PIPE_HOOKS.cell.push((td, { item, stage, extras }) => {
  const d = extras?.eta?.decisions?.[`${item.id}/${stage.id}`];
  const text = pipePhoneChipText(d?.source, S.state?.clients?.clients);
  if (!text) return;
  const chip = document.createElement("span");
  chip.className = "qchip pipe-phone-chip";
  chip.textContent = text;
  td.append(chip);
});
