"use strict";

// Content pipeline board, decisions (P18 gate menu on stage headers, P16 A/B/C pick cards). Uses the head and cell hooks.
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, never innerHTML.

// P18: the user's own gate per stage. It wins over the file both ways; "" goes back to the
// app's floor. Loosening to auto asks first, in the window.
const PIPE_GATE_OPTS = [["", "as the file (app floor)"], ["user", "your review"], ["check", "agent check"], ["auto", "automatic"]];

PIPE_HOOKS.head.push((th, { pid, stage, app }) => {
  const g = app.gates?.[stage.id] || {};
  const mine = g.user || "";
  const box = h("div", "pipe-gate-set");
  const sel = h("select", "pipe-gate-sel");
  sel.title = "Your gate for this stage: it wins over what the file says";
  for (const [v, label] of PIPE_GATE_OPTS) {
    const o = h("option", null, label);
    o.value = v;
    sel.append(o);
  }
  sel.value = mine;
  box.append(sel);
  if (mine && g.file && g.file !== mine) box.append(h("div", "pipe-dim", `the file asks for ${g.file}`));
  const send = (gate) => {
    sel.disabled = true;
    ipcCall("pipeline_gate", { pipeline: pid, stage: stage.id, gate })
      .then(() => { toast(`Gate for ${stage.id}: ${gate || "as the file"}`); renderPipelines(); })
      .catch((e) => { toast(e.message, true); renderPipelines(); });
  };
  sel.onchange = () => {
    const gate = sel.value || null;
    if (gate !== "auto" || g.gate === "auto") return send(gate);
    // Loosening to auto: ask in the window first.
    sel.disabled = true;
    const ask = h("div", "pipe-gate-ask");
    ask.append(h("div", null, "This stage will run without your review."));
    const go = h("button", "btn sm primary", "Run without review");
    const no = h("button", "btn sm", "Cancel");
    const row = h("div", "pipe-acts");
    row.append(go, no);
    ask.append(row);
    box.append(ask);
    no.onclick = () => { ask.remove(); sel.value = mine; sel.disabled = false; };
    go.onclick = () => { ask.remove(); send(gate); };
  };
  th.append(box);
});
