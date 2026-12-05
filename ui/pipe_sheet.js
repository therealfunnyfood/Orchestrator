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
// fails to decode says so in its place. Click a thumb: the lightbox at that image.
function pipeSheet(box, pid, item, stage, imgs) {
  box.textContent = "";
  box.classList.remove("hidden");
  const head = h("div", "pipe-preview-h");
  const close = h("button", "btn sm", "Close");
  close.onclick = () => { box.textContent = ""; box.classList.add("hidden"); };
  head.append(h("span", "mono", `${item.id} · ${stage.id} · contact sheet (${imgs.length})`), close);
  const grid = h("div", "pipe-sheet");
  imgs.forEach((o, i) => {
    const fig = h("figure", "pipe-sheet-cell");
    const img = h("img");
    img.loading = "lazy";
    img.alt = o;
    img.title = o;
    img.onerror = () => img.replaceWith(h("div", "pipe-sheet-miss sub", "can't show"));
    img.src = pipeFileUrl(pid, item.id, stage.id, o, "thumb");
    fig.onclick = () => pipeSheetLightbox(pid, item, stage, imgs, i);
    fig.append(img, h("figcaption", "pipe-dim", pipeBase(o)));
    grid.append(fig);
  });
  box.append(head, grid);
  box.scrollIntoView({ block: "nearest" });
}

// One lightbox at a time, over the page: the full image (same URL rule, full size), its name,
// ← → and Close. ←/→/Esc work only while it is open: the key listener is added here and
// removed by close, which every way out goes through.
let PIPE_SHEET_LB = null;

function pipeSheetLightbox(pid, item, stage, imgs, start) {
  if (PIPE_SHEET_LB) PIPE_SHEET_LB();
  let i = start;
  const lb = h("div", "pipe-sheet-lb");
  const img = h("img");
  const cap = h("div", "pipe-sheet-cap mono");
  const prev = h("button", "btn sm", "←");
  const next = h("button", "btn sm", "→");
  const x = h("button", "btn sm", "Close");
  const show = () => {
    img.alt = imgs[i];
    cap.textContent = `${i + 1} / ${imgs.length} · ${imgs[i]}`;
    img.src = pipeFileUrl(pid, item.id, stage.id, imgs[i]);
  };
  img.onerror = () => { cap.textContent = `${i + 1} / ${imgs.length} · can't show ${imgs[i]}`; };
  const step = (d) => { i = (i + d + imgs.length) % imgs.length; show(); };
  const onKey = (e) => {
    const act = { ArrowLeft: () => step(-1), ArrowRight: () => step(1), Escape: () => close() }[e.key];
    if (!act) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    act();
  };
  const close = () => {
    document.removeEventListener("keydown", onKey, true);
    lb.remove();
    PIPE_SHEET_LB = null;
  };
  prev.onclick = () => step(-1);
  next.onclick = () => step(1);
  x.onclick = close;
  lb.onclick = (e) => { if (e.target === lb) close(); };
  const bar = h("div", "pipe-sheet-bar");
  bar.append(prev, cap, next, x);
  lb.append(img, bar);
  document.body.append(lb);
  PIPE_SHEET_LB = close;
  document.addEventListener("keydown", onKey, true);
  show();
}
