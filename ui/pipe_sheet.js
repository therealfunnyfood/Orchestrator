"use strict";

// Content pipeline board, contact sheet (P14), wave-3 Slice 5.
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, no HTML sinks.
// Display only: nothing here decides anything. Every image loads through pipeFileUrl, the rule
// pipePreview uses (pipeline/item/stage/listed path); the grid asks for size=thumb.

const PIPE_SHEET_MIN = 4;

// A stage cell listing at least PIPE_SHEET_MIN image outputs gets "Contact sheet (n)".
PIPE_HOOKS.cell.push((td, { pid, item, stage, st, preview }) => {
  const imgs = (st?.outputs || []).filter(pipeIsImg);
  if (imgs.length < PIPE_SHEET_MIN) return;
  const b = h("button", "btn sm pipe-sheet-open", `Contact sheet (${imgs.length})`);
  b.onclick = () => pipeSheet(preview, pid, item, stage, imgs);
  td.append(b);
});

// The grid, in the board's preview box (replacing what it showed). A thumb that is refused or
// fails to decode says so in its place. Click a thumb: the image viewer at that image.
function pipeSheet(box, pid, item, stage, imgs) {
  pipePreviewHead(box, `${item.id} · ${stage.id} · contact sheet (${imgs.length})`);
  const grid = h("div", "pipe-sheet");
  imgs.forEach((o, i) => {
    const fig = h("figure", "pipe-sheet-cell");
    const img = h("img");
    img.loading = "lazy";
    img.alt = o;
    img.title = o;
    img.onerror = () => img.replaceWith(h("div", "pipe-sheet-miss sub", "can't show"));
    img.src = pipeFileUrl(pid, item.id, stage.id, o, "thumb");
    fig.onclick = () => pipeSheetOpen(pid, item, stage, imgs, i);
    fig.append(img, h("figcaption", "pipe-dim", pipeBase(o)));
    grid.append(fig);
  });
  box.append(grid);
  box.scrollIntoView({ block: "nearest" });
}

// The shared image viewer (app.js lightbox): zoom, pan, and ←/→ over the sheet's images, with
// each one's position and name as the caption. Full size, same URL rule as the grid.
function pipeSheetOpen(pid, item, stage, imgs, start) {
  const items = imgs.map((o) => ({ src: pipeFileUrl(pid, item.id, stage.id, o), cap: o }));
  lightbox(items[start].src, { items, i: start });
}
