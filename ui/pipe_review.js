"use strict";

// Content pipeline board, review (P17 batch review, P19 redo chips). Uses the page and redo hooks.
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: shown with textContent / properties only.
// Decides only through pipeSend / pipePick in app.js (the one send site per op): the same seal,
// fingerprint check and "outputs changed" refusal as the board.

// P19: the built-in redo chips. App constants only: a chip becomes the user's own words, so it is
// never taken from the pipeline file or the board.
const PIPE_REDO_CHIPS = Object.freeze(["Too long", "Too short", "Wrong tone", "Off brief", "Factual error", "Audio levels", "Pacing", "Image quality"]);

// A click adds "<chip>; " to the note; the note is still the user's to finish and send.
PIPE_HOOKS.redo.push((form, note) => {
  const row = h("div", "pipe-chips");
  for (const chip of PIPE_REDO_CHIPS) {
    const b = h("button", "btn sm pipe-chip", chip);
    b.type = "button";
    b.onclick = () => {
      const add = `${chip}; `;
      if (note.maxLength > 0 && note.value.length + add.length > note.maxLength) return toast("The note is at its length limit", true);
      note.value += add;
      note.focus();
    };
    row.append(b);
  }
  note.before(row);
});

// P17: every stage of this workspace waiting for review, oldest first, in a full-screen layer of
// this window. Read-only; decisions go through pipeSend / pipePick.
const PIPE_QUEUE_URL = "/api/pipeline-queue";
const PR = { box: null, items: [], i: 0, seq: 0, gen: 0, busy: false, ready: false, seen: new Map(), redo: false };
const pipeReviewKeyOf = (it) => `${it.pipeline}\n${it.item}\n${it.stage}`;

PIPE_HOOKS.page.push((bar) => {
  const b = h("button", "btn sm hidden", "Review all");
  b.onclick = pipeReviewOpen;
  bar.append(b);
  api(PIPE_QUEUE_URL).then((q) => {
    const n = (q.items || []).length;
    b.textContent = `Review all (${n})`;
    b.classList.toggle("hidden", !n);
  }).catch(() => {});
});

function pipeReviewOpen() {
  if (PR.box) return;
  PR.box = h("div", "pipe-review");
  PR.i = 0;
  PR.seen = new Map();
  document.body.append(PR.box);
  document.addEventListener("keydown", pipeReviewKey, true);
  pipeReviewLoad();
}

function pipeReviewClose() {
  if (!PR.box) return;
  document.removeEventListener("keydown", pipeReviewKey, true);
  PR.box.remove();
  PR.box = null;
  PR.gen++;
}

// (Re)load the queue, keeping the place; every entry is shown afresh (its files load again).
async function pipeReviewLoad() {
  const seq = ++PR.seq;
  let q;
  try { q = await api(PIPE_QUEUE_URL); } catch (e) { q = { items: [], error: e.message }; }
  if (seq !== PR.seq || !PR.box) return;
  PR.items = q.items || [];
  PR.i = Math.max(0, Math.min(PR.i, PR.items.length - 1));
  pipeReviewRender(q.error);
}

function pipeReviewGo(d) {
  if (!PR.items.length) return;
  PR.i = (PR.i + d + PR.items.length) % PR.items.length;
  pipeReviewRender();
  PR.box.scrollTop = 0;
}

// Calls done() once the file pipePreview put in `box` has loaded (image load, media metadata,
// text fetched) and is still shown; never for a refused, unpreviewable or closed file.
function pipeReviewWatch(box, done) {
  const el = box.querySelector("img, video, audio, pre.pipe-text");
  if (!el) return;
  const shown = () => { if (el.isConnected) done(); };
  if (el.tagName === "PRE") {
    new MutationObserver((_, o) => { o.disconnect(); shown(); }).observe(el, { childList: true, characterData: true, subtree: true });
  } else if (el.tagName === "IMG") {
    if (el.complete && el.naturalWidth) shown(); else el.addEventListener("load", shown, { once: true });
  } else if (el.readyState >= 1) shown();
  else el.addEventListener("loadedmetadata", shown, { once: true });
}

function pipeReviewRender(error) {
  const box = PR.box;
  const gen = ++PR.gen;
  PR.ready = false;
  PR.redo = false;
  box.textContent = "";
  const page = h("div", "pipe-review-page");
  const head = h("div", "pipe-review-h");
  const close = h("button", "btn sm", "Close (Esc)");
  close.onclick = pipeReviewClose;
  const it = PR.items[PR.i];
  head.append(h("b", null, it ? `Review ${PR.i + 1} of ${PR.items.length}` : "Review"), close);
  page.append(head);
  box.append(page);
  if (error) page.append(h("div", "sub", error));
  if (!it) {
    page.append(h("div", "sub", "Nothing in this workspace is waiting for your review."));
    return;
  }
  page.append(h("div", "mono", `${it.pipeline} · ${it.item} · ${it.stage}`));
  if (it.waiting_since) page.append(h("div", "sub", `Waiting since ${pipeTime(new Date(it.waiting_since * 1000))}`));
  const key = pipeReviewKeyOf(it);
  if (PR.seen.has(key) && PR.seen.get(key) !== it.fingerprint) page.append(h("div", "pipe-review-changed", "Changed, review again: the outputs are new since you last saw them."));
  PR.seen.set(key, it.fingerprint);
  if (it.problem) page.append(h("div", "pipe-review-problem", `Can't be approved: ${it.problem}`));
  const choices = it.choices || [];
  const files = [...(it.outputs || []), ...choices.filter((c) => c.path).map((c) => c.path)];
  let left = files.length;
  const loaded = () => {
    if (gen !== PR.gen || left <= 0) return;
    if (--left === 0) { PR.ready = true; pipeReviewButtons(); }
  };
  for (const path of it.outputs || []) {
    const pv = h("div", "pipe-preview");
    page.append(pv);
    pipePreview(pv, it.pipeline, it.item, it.stage, path);
    pipeReviewWatch(pv, loaded);
  }
  choices.forEach((c, n) => {
    const row = h("div", "pipe-review-choice");
    if (!it.problem) {
      const b = h("button", "btn sm pipe-review-pick", `${n + 1}`);
      b.onclick = () => pipeReviewPick(n);
      row.append(b);
    }
    row.append(h("span", null, ` ${c.label || c.id}`));
    page.append(row);
    if (c.path) {
      const pv = h("div", "pipe-preview");
      page.append(pv);
      pipePreview(pv, it.pipeline, it.item, it.stage, c.path);
      pipeReviewWatch(pv, loaded);
    }
  });
  const acts = h("div", "pipe-acts pipe-review-acts");
  const back = h("button", "btn sm", "← Back (P)");
  const next = h("button", "btn sm", "Next (N) →");
  const ap = h("button", "btn sm primary pipe-review-approve", "Approve (A)");
  const rd = h("button", "btn sm pipe-review-redo", "Redo (R)");
  back.onclick = () => pipeReviewGo(-1);
  next.onclick = () => pipeReviewGo(1);
  ap.onclick = pipeReviewApprove;
  rd.onclick = pipeReviewRedo;
  if (!it.problem && !choices.length) acts.append(ap);
  acts.append(rd, back, next);
  page.append(acts, h("div", "sub pipe-review-hint", ""));
  if (!left) PR.ready = true;
  pipeReviewButtons();
}

// Approve and pick are on only once every file was shown, and while no call is in flight.
function pipeReviewButtons() {
  const box = PR.box;
  if (!box) return;
  const it = PR.items[PR.i];
  const can = PR.ready && !PR.busy;
  for (const b of box.querySelectorAll(".pipe-review-approve, .pipe-review-pick")) b.disabled = !can;
  for (const b of box.querySelectorAll(".pipe-review-redo")) b.disabled = PR.busy;
  const hint = box.querySelector(".pipe-review-hint");
  if (hint && it) {
    hint.textContent = PR.busy ? "Sending…"
      : !PR.ready ? "Approve and pick turn on once every file has loaded here (a file that can't be shown keeps them off: decide on the board)."
      : it.problem ? "This stage can't be approved; ask for a redo (R)."
      : (it.choices || []).length ? "Pick one with 1-9, or ask for a redo (R)."
      : "A approve · R redo · N/→ next · P/← back · Esc close";
  }
}

function pipeReviewApprove() {
  const it = PR.items[PR.i];
  if (!it || !PR.ready || PR.busy || it.problem || (it.choices || []).length) return;
  pipeReviewSend(() => pipeSend(it.pipeline, it.item, it.stage, "approve", it.fingerprint, ""), `Approved ${it.item} · ${it.stage}`);
}

function pipeReviewPick(n) {
  const it = PR.items[PR.i];
  const c = it?.choices?.[n];
  if (!c || it.problem || !PR.ready || PR.busy) return;
  pipeReviewSend(() => pipePick(it.pipeline, it.item, it.stage, c.id, it.fingerprint), `Picked ${n + 1} for ${it.item} · ${it.stage}`);
}

function pipeReviewRedo() {
  const it = PR.items[PR.i];
  const acts = PR.box?.querySelector(".pipe-review-acts");
  if (!it || !acts || PR.redo || PR.busy) return;
  PR.redo = true;
  const { form, note, cancel } = pipeRedoForm(it.pipeline, it.item, it.stage,
    (text) => pipeReviewSend(() => pipeSend(it.pipeline, it.item, it.stage, "redo", it.fingerprint, text), `Redo sent for ${it.item} · ${it.stage}`));
  acts.after(form);
  note.focus();
  cancel.onclick = () => { form.remove(); PR.redo = false; };
}

// One call in flight; after it (done or refused) the queue reloads and the entry is shown afresh.
// The entry is not ready from the moment the call starts, and busy lasts until the reloaded queue
// has drawn, so no key reaches the entry just decided (or its old fingerprint) again.
function pipeReviewSend(call, ok) {
  if (PR.busy) return;
  PR.busy = true;
  PR.ready = false;
  pipeReviewButtons();
  call().then(() => toast(ok)).catch((e) => toast(e.message, true)).finally(async () => {
    await pipeReviewLoad();
    PR.busy = false;
    pipeReviewButtons();
  });
}

// Keys: ignored in text fields, on auto-repeat and with a modifier.
function pipeReviewKey(e) {
  if (!PR.box || e.repeat || e.ctrlKey || e.metaKey || e.altKey || ivOpen()) return; // the image viewer on top owns the keys
  if (e.target?.closest?.("input, textarea, select, [contenteditable]")) return;
  const k = e.key;
  if (k === "Escape") pipeReviewClose();
  else if (k === "ArrowRight" || k === "n" || k === "N") pipeReviewGo(1);
  else if (k === "ArrowLeft" || k === "p" || k === "P") pipeReviewGo(-1);
  else if (k === "a" || k === "A") pipeReviewApprove();
  else if (k === "r" || k === "R") pipeReviewRedo();
  else if (/^[1-9]$/.test(k)) pipeReviewPick(Number(k) - 1);
  else return;
  e.preventDefault();
  e.stopPropagation();
}
