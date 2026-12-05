"use strict";

// Content pipeline board, items (P24 progress + ETA, P7 timeline card). Uses the item hook and extras.eta.
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, never innerHTML.
// Display only: nothing here decides anything. Times and decisions come from the app (extras.eta).

// The item whose timeline card is open: { ws, pid, item }, kept across live refreshes.
let PIPE_CARD = null;

// Seconds as "40s", "12m", "3h 5m", "2d 4h".
function pipeDur(s) {
  s = Math.max(0, Math.round(Number(s) || 0));
  if (s < 60) return `${s}s`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m}m`;
  const hr = Math.floor(m / 60);
  if (hr < 24) return m % 60 ? `${hr}h ${m % 60}m` : `${hr}h`;
  const d = Math.floor(hr / 24);
  return hr % 24 ? `${d}d ${hr % 24}h` : `${d}d`;
}

// "~5m left", "~5m–12m left", or why there is no estimate; "+ your reviews" when a stage left waits for the user.
function pipeEtaText(e) {
  if (!e) return "";
  if (e.total && e.done >= e.total) return "finished";
  let t;
  if (e.eta_lo == null || e.eta_hi == null) t = e.note || "no history yet";
  else {
    const lo = pipeDur(e.eta_lo), hi = pipeDur(e.eta_hi);
    t = `~${lo === hi ? lo : `${lo}–${hi}`} left`;
  }
  return e.reviews ? `${t} + your reviews` : t;
}

// Item hook: a progress bar and the ETA range under the item's name; clicking the name opens its timeline card.
PIPE_HOOKS.item.push((el, ctx) => {
  const e = ctx.extras?.eta?.items?.[ctx.item.id];
  if (e) {
    const bar = h("div", "pipe-prog");
    const fill = h("div", "pipe-prog-fill");
    fill.style.width = `${e.total ? Math.round((100 * e.done) / e.total) : 0}%`;
    bar.append(fill);
    bar.title = `${e.done} of ${e.total} stages done`;
    el.append(bar, h("div", "pipe-dim pipe-eta", `${e.done}/${e.total} · ${pipeEtaText(e)}`));
  }
  el.classList.add("pipe-item-open");
  el.title = "Show this item's timeline";
  el.onclick = () => {
    PIPE_CARD = { ws: S.pipe.ws, pid: ctx.pid, item: ctx.item.id };
    renderPipelines();
  };
});

// Page hook: (re)draw the open card above the preview once the board is built.
PIPE_HOOKS.page.push((_bar, ctx) => {
  if (!PIPE_CARD || PIPE_CARD.ws !== S.pipe.ws || PIPE_CARD.pid !== ctx.pid) return;
  const m = ctx.one?.pipeline;
  const it = (m?.items || []).find((x) => x.id === PIPE_CARD.item);
  if (!it) { PIPE_CARD = null; return; }
  ctx.preview.before(pipeCard(m, ctx.pid, it, ctx.one.app || {}, ctx.one.extras?.eta || {}, ctx.preview, ctx.one));
});

// The timeline card (P7): each stage in order as the board's cell shows it (pipeCell: the app's
// review state, agent, times, outputs and check evidence opening in the board's preview, notes),
// plus the app's decision (when, from where) and the stage's median. Display only: the card has
// no Approve / Redo (those stay on the board). PIPE_HOOKS.card runs on the built card.
function pipeCard(m, pid, it, app, eta, preview, one) {
  const card = h("div", "pipe-card");
  const head = h("div", "pipe-card-h");
  const title = h("div");
  title.append(h("b", null, it.title || it.id), h("span", "pipe-dim mono", ` ${it.id}`));
  const close = h("button", "btn sm", "Close");
  close.onclick = () => { PIPE_CARD = null; card.remove(); };
  head.append(title, close);
  card.append(head);
  const e = eta.items?.[it.id];
  if (e) card.append(h("div", "pipe-dim", `${e.done} of ${e.total} stages done · ${pipeEtaText(e)}`));
  const ol = h("ol", "pipe-tl");
  for (const s of m.stages || []) {
    const li = h("li", "pipe-tl-step");
    li.append(h("b", null, s.label || s.id));
    const med = eta.stages?.[s.id];
    li.append(h("div", "pipe-dim", med?.median != null
      ? `usually takes ${pipeDur(med.median)} (median of ${med.runs} runs)`
      : `no timing yet (${med?.runs || 0} of 3 runs seen)`));
    const cell = pipeCell(it.stages?.[s.id], pid, it.id, s, preview, app.cells?.[`${it.id}/${s.id}`]);
    cell.querySelector(".pipe-decide")?.remove();
    const body = h("div", cell.className);
    body.append(...cell.childNodes);
    li.append(body);
    const d = eta.decisions?.[`${it.id}/${s.id}`];
    if (d) {
      const what = d.pick ? `you picked ${d.pick}` : d.verdict === "approved" ? "you approved" : d.verdict === "redo" ? "you asked for a redo" : `you decided: ${d.verdict}`;
      const at = d.at ? new Date(d.at * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "";
      li.append(h("div", "pipe-tl-dec", `${what}${at ? ` · ${at}` : ""}${d.source ? ` · from the ${d.source}` : ""}`));
      if (d.note && d.verdict !== "redo") { const n = h("div", "pipe-note", `your note: ${d.note}`); n.title = d.note; li.append(n); }
    }
    ol.append(li);
  }
  card.append(ol, h("div", "pipe-dim", "Only the latest decision per stage is kept. Time waiting for your review isn't in the estimates."));
  pipeHook("card", card, { pid, item: it, one });
  return card;
}
