"use strict";

// Content pipeline board, cast (P21 role strip above the board, role colour on cells). Uses the page and cell hooks and extras.cast.
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, never innerHTML.

// Colour index (0..7, from the server: a stable hash of the role id) → class pipe-c<n>.
const pipeCastClass = (r) => (Number.isInteger(r?.colour) && r.colour >= 0 && r.colour < 8 ? `pipe-c${r.colour}` : "");

// The strip of roles above the board: label, thread (only one of this workspace; the server
// leaves it null otherwise), its state and what it works on.
PIPE_HOOKS.page.push((bar, ctx) => {
  const cast = ctx.one?.extras?.cast;
  if (!Array.isArray(cast) || !cast.length) return;
  const strip = h("div", "pipe-cast");
  for (const r of cast) {
    const chip = h("div", `pipe-role ${pipeCastClass(r)}`);
    chip.append(h("b", null, r.label || r.id));
    const state = r.state === "working" ? "working" : r.state === "idle" ? "idle" : "no thread";
    chip.append(h("span", "pipe-dim", r.thread ? ` · ${r.thread} · ${state}` : ` · ${state}`));
    if (r.item) chip.append(h("span", "pipe-dim mono", ` · on ${r.item}/${r.stage || ""}`));
    chip.title = r.id;
    strip.append(chip);
  }
  bar.after(strip);
});

// The stage's role colour as the cell's left border.
PIPE_HOOKS.cell.push((td, ctx) => {
  const r = (ctx.extras?.cast || []).find((x) => x.id === ctx.stage?.role);
  const c = pipeCastClass(r);
  if (c) td.classList.add("pipe-cast-cell", c);
});
