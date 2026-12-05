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

// P16: a stage whose item lists choices is decided by a pick (which approves it). One card
// per choice, side by side: its label (agent text: textContent only), a preview of its file
// in the board's preview box, and Pick. The pick is bound to the fingerprint of what this
// board showed; if anything changed since, the app refuses and the board reloads.
PIPE_HOOKS.cell.push((td, { pid, item, stage, st, cell, preview }) => {
  const choices = st?.choices || [];
  if (!choices.length || !cell) return;
  const canPick = cell.state === "awaiting" && cell.fingerprint && !cell.problem;
  if (!canPick && !cell.pick) return;
  const cards = h("div", "pipe-cards");
  const btns = [];
  for (const c of choices) {
    const card = h("div", "pipe-pick-card" + (cell.pick === c.id ? " picked" : ""));
    card.append(h("div", "pipe-card-label", c.label || c.id), h("div", "pipe-dim mono", c.id));
    if (c.path) {
      const pv = h("button", "btn sm", "Preview");
      pv.title = c.path;
      pv.onclick = () => pipePreview(preview, pid, item.id, stage.id, c.path);
      card.append(pv);
    }
    if (cell.pick === c.id) card.append(h("div", "pipe-dim", "✓ your pick"));
    if (canPick) {
      const b = h("button", "btn sm primary", "Pick");
      btns.push(b);
      b.onclick = () => {
        btns.forEach((x) => (x.disabled = true));
        ipcCall("pipeline_pick", { pipeline: pid, item: item.id, stage: stage.id, choice: c.id, fingerprint: cell.fingerprint })
          .then(() => { toast(`Picked ${c.id} for ${item.id} · ${stage.id}`); renderPipelines(); })
          .catch((e) => { toast(e.message, true); renderPipelines(); });
      };
      card.append(b);
    }
    cards.append(card);
  }
  td.append(cards);
});
