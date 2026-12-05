"use strict";

// Content pipeline board, cast (P21 role strip above the board, role colour on cells). Uses the page and cell hooks and extras.cast.
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, never innerHTML.

// The server's colour index (a stable hash of the role id, below CAST_COLOURS) → class pipe-c<n>.
const pipeCastClass = (r) => (Number.isInteger(r?.colour) && r.colour >= 0 ? `pipe-c${r.colour}` : "");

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
    if (r.thread) {
      // P22: opens the role's thread in the side pane, where the user types (no send path here).
      const open = h("button", "btn sm pipe-role-open", r.thread);
      open.title = `Open ${r.thread} in the side pane`;
      open.onclick = () => openSide(r.thread);
      chip.append(h("span", "pipe-dim", " · "), open);
    }
    chip.append(h("span", "pipe-dim", ` · ${state}`));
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
