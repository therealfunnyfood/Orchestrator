"use strict";

// Content pipeline board, board (P8 filters and search, P10 bottleneck strip, P11 cover thumbnail). Uses the item, page and head hooks.
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, never innerHTML.
// Display only: nothing here decides anything.

// Every file a stage lists (outputs, choices' paths, check evidence): the files the server
// previews for that item and stage, and the only ones a cover can be.
const pipeListed = (st) => [...(st?.outputs || []), ...(st?.choices || []).map((c) => c.path).filter(Boolean), ...(st?.check?.evidence ? [st.check.evidence] : [])];
const pipeIsImg = (p) => PIPE_IMG.includes((String(p).match(/\.([A-Za-z0-9]+)$/)?.[1] || "").toLowerCase());

// P11: the item's cover (with the first stage that lists it), else its first image output in
// stage order; null if neither.
function pipeThumbOf(it, m) {
  const stages = m.stages || [];
  if (it.cover && pipeIsImg(it.cover)) {
    const s = stages.find((s) => pipeListed(it.stages?.[s.id]).includes(it.cover));
    if (s) return { stage: s.id, path: it.cover };
  }
  for (const s of stages) {
    const o = (it.stages?.[s.id]?.outputs || []).find(pipeIsImg);
    if (o) return { stage: s.id, path: o };
  }
  return null;
}

// A 48 px thumbnail, fetched like any preview (pipeline/item/stage/listed path) with
// size=thumb; any refusal or decode error just removes it. Click: the full preview.
PIPE_HOOKS.item.push((td, { pid, item, m, preview }) => {
  const t = pipeThumbOf(item, m);
  if (!t) return;
  const q = new URLSearchParams({ t: ORCH.token, item: item.id, stage: t.stage, path: t.path, size: "thumb" });
  const img = h("img", "pipe-thumb");
  img.loading = "lazy";
  img.alt = "";
  img.title = t.path;
  img.width = 48;
  img.height = 48;
  img.onerror = () => img.remove();
  img.onclick = () => pipePreview(preview, pid, item.id, t.stage, t.path);
  img.src = `/api/pipelines/${encodeURIComponent(pid)}/file?${q}`;
  td.prepend(img);
});

// P8: filter state per workspace|pipeline, kept across live refreshes (the board is rebuilt).
const PIPE_FILTERS = new Map();
const pipeFilterOf = (key) => {
  if (!PIPE_FILTERS.has(key)) PIPE_FILTERS.set(key, { q: "", status: "", stage: "", role: "", mine: false, showArch: false });
  return PIPE_FILTERS.get(key);
};

// Archived rows (P30) show while search text is set (so they stay findable) or the user chose
// "n archived · show" (f.showArch, pipe_status.js): set here only.
// The page's "n archived · show/hide" button (its count in data-n) is relabelled here too.
const pipeShowArch = (wrap, f) => {
  const on = !!f.q.trim() || !!f.showArch;
  wrap.classList.toggle("pipe-show-archived", on);
  const b = wrap.parentElement && $(".pipe-arch-show", wrap.parentElement);
  if (b) b.textContent = `${b.dataset.n} archived · ${on ? "hide" : "show"}`;
  return on;
};

// Which board's search box has the typing focus, and its caret, recorded as the user types,
// before any refresh: a live refresh removes the old box, and whether that fires blur (and
// when) must not matter. Cleared only when the user moves focus or clicks elsewhere.
const PIPE_SEARCH = { key: null, start: 0, end: 0 };
const pipeSearchAway = (e) => { if (!e.target?.classList?.contains("pipe-search")) PIPE_SEARCH.key = null; };
document.addEventListener("focusin", pipeSearchAway);
document.addEventListener("pointerdown", pipeSearchAway);

// Does row `tr` pass filter `f`? Search: title or id. The other filters ask for one cell (of
// the chosen stage / the role's stages) that matches them all, by the S0 data attributes and
// the app's review state ("waiting on me" = awaiting your review).
function pipeRowPasses(tr, f, m, app) {
  const it = (m.items || []).find((x) => x.id === tr.dataset.item);
  if (!it) return true;
  const q = f.q.trim().toLowerCase();
  if (q && !String(it.title || "").toLowerCase().includes(q) && !it.id.toLowerCase().includes(q)) return false;
  if (!f.status && !f.stage && !f.role && !f.mine) return true;
  const roleOf = new Map((m.stages || []).map((s) => [s.id, s.role || ""]));
  return [...tr.querySelectorAll("td[data-stage]")].some((td) => {
    const sid = td.dataset.stage;
    if (f.stage && sid !== f.stage) return false;
    if (f.role && roleOf.get(sid) !== f.role) return false;
    if (td.dataset.st === "none") return false;
    if (f.status && td.dataset.st !== f.status) return false;
    return !f.mine || app.cells?.[`${it.id}/${sid}`]?.state === "awaiting";
  });
}

function pipeApplyFilter(page, f, m, app, count, arch) {
  const wrap = $(".pipe-wrap", page);
  if (!wrap) return;
  const rows = [...wrap.querySelectorAll("tr[data-item]")];
  // Archived rows count only while search text looks in them (P30).
  const live = f.q.trim() ? rows : rows.filter((tr) => !arch.has(tr.dataset.item));
  let shown = 0;
  for (const tr of rows) {
    const ok = pipeRowPasses(tr, f, m, app);
    tr.classList.toggle("pipe-filtered", !ok);
    if (ok && live.includes(tr)) shown++;
  }
  pipeShowArch(wrap, f);
  const any = f.q.trim() || f.status || f.stage || f.role || f.mine;
  count.textContent = any ? `${shown} of ${live.length} items match` : "";
}

function pipeSelect(label, opts, value, onchange) {
  const sel = h("select");
  sel.title = label;
  for (const [v, t] of [["", `any ${label}`], ...opts]) {
    const o = h("option", null, t);
    o.value = v;
    sel.append(o);
  }
  sel.value = opts.some(([v]) => v === value) ? value : "";
  sel.onchange = () => onchange(sel.value);
  return sel;
}

PIPE_HOOKS.page.push((bar, { pid, one, page }) => {
  const m = one?.pipeline;
  if (!m || !(m.items || []).length) return;
  const app = one.app || {};
  const key = `${S.pipe.ws}|${pid}`;
  const f = pipeFilterOf(key);
  const box = h("div", "pipe-filter");
  const count = h("span", "pipe-dim");
  const arch = new Set(Array.isArray(one.extras?.status?.archived) ? one.extras.status.archived : []);
  const apply = () => pipeApplyFilter(page, f, m, app, count, arch);
  const q = h("input", "pipe-search");
  q.type = "search";
  q.placeholder = "Search items (title or id)";
  q.value = f.q;
  q.oninput = () => { f.q = q.value; apply(); };
  const caret = () => { PIPE_SEARCH.key = key; PIPE_SEARCH.start = q.selectionStart ?? q.value.length; PIPE_SEARCH.end = q.selectionEnd ?? q.value.length; };
  for (const ev of ["focus", "input", "keyup", "mouseup", "select"]) q.addEventListener(ev, caret);
  const status = pipeSelect("status", PIPE_STATUSES.map((s) => [s, s]), f.status, (v) => { f.status = v; apply(); });
  const stage = pipeSelect("stage", (m.stages || []).map((s) => [s.id, s.label || s.id]), f.stage, (v) => { f.stage = v; apply(); });
  const role = pipeSelect("role", (m.roles || []).map((r) => [r.id, r.label || r.id]), f.role, (v) => { f.role = v; apply(); });
  // A kept stage or role the file no longer has is dropped, never left hiding rows.
  f.stage = stage.value;
  f.role = role.value;
  const mine = h("input");
  mine.type = "checkbox";
  mine.checked = f.mine;
  mine.onchange = () => { f.mine = mine.checked; apply(); };
  const mineL = h("label", "pipe-mine");
  mineL.append(mine, document.createTextNode(" waiting on me"));
  box.append(q, status, stage);
  if ((m.roles || []).length) box.append(role);
  box.append(mineL, count);
  bar.after(box);
  apply();
  pipeStrip(page, app, one.extras || {});
  // A live refresh rebuilds the bar: keep typing in it, caret where it was (the app's own
  // input, in its own window).
  if (PIPE_SEARCH.key === key) {
    const { start, end } = PIPE_SEARCH;
    queueMicrotask(() => {
      const n = q.value.length;
      q.setSelectionRange(Math.min(start, n), Math.min(end, n));
      q.focus(); // its focus listener records the restored caret, not a default one
    });
  }
});

// P10: a strip under each stage header, filled by pipeStrip once the rows exist. The median is
// the stage's agent work time (extras.eta), not review wait time, so it says "usual work".
PIPE_HOOKS.head.push((th, { stage, extras }) => {
  const strip = h("div", "pipe-neck");
  strip.dataset.stage = stage.id;
  const med = extras?.eta?.stages?.[stage.id]?.median;
  strip.dataset.usual = med != null ? `usual work ${pipeDur(med)}` : "";
  th.append(strip);
});

// "n working · n wait on you · usual work 12m" per stage, not counting archived items
// (extras.status.archived, P30; null before that: every row counts). The stage with most
// items waiting on you gets a mark.
function pipeStrip(page, app, extras) {
  const arch = new Set(Array.isArray(extras.status?.archived) ? extras.status.archived : []);
  const rows = [...page.querySelectorAll(".pipe-wrap tr[data-item]")].filter((tr) => !arch.has(tr.dataset.item));
  let most = null, mostN = 0;
  for (const el of page.querySelectorAll(".pipe-neck[data-stage]")) {
    const sid = el.dataset.stage;
    let working = 0, waiting = 0;
    for (const tr of rows) {
      if ([...tr.querySelectorAll("td[data-stage]")].some((td) => td.dataset.stage === sid && td.dataset.st === "working")) working++;
      if (app.cells?.[`${tr.dataset.item}/${sid}`]?.state === "awaiting") waiting++;
    }
    el.textContent = [`${working} working`, `${waiting} wait on you`, el.dataset.usual].filter(Boolean).join(" · ");
    if (waiting > mostN) { most = el; mostN = waiting; }
  }
  if (most) {
    most.classList.add("pipe-neck-max");
    most.title = "The stage with most items waiting on you";
    most.prepend(h("span", "pipe-neck-mark", "⚑ "));
  }
}
