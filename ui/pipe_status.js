"use strict";

// Content pipeline board, status (P25 stalled-stage heads-up, P30 archive finished items).
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, never innerHTML.
// Archives only through the window's IPC op pipeline_archive; never decides a stage.
// extras.status (pipeline_status.rs): { stalled: ["item/stage"], archived: [ids archived and
// still finished], finished: [ids] }; null before it loads.

const pipeStatusOf = (extras) => {
  const s = extras?.status || {};
  const list = (x) => (Array.isArray(x) ? x : []);
  return { stalled: new Set(list(s.stalled)), archived: new Set(list(s.archived)), finished: list(s.finished) };
};

// The one send site of pipeline_archive.
function pipeArchive(pid, items, archived) {
  ipcCall("pipeline_archive", { pipeline: pid, items, archived })
    .then(() => { toast(archived ? `Archived ${items.length} item${items.length === 1 ? "" : "s"}` : "Unarchived"); renderPipelines(); })
    .catch((e) => { toast(e.message, true); renderPipelines(); });
}

// "⏳ stalled": the app's stalled-stage heads-up is open for this cell.
PIPE_HOOKS.cell.push((td, { item, stage, extras }) => {
  if (!pipeStatusOf(extras).stalled.has(`${item.id}/${stage.id}`)) return;
  const b = h("div", "pipe-stalled", "⏳ stalled");
  b.title = "Working for more than 3 times this stage's usual time (see Needs you)";
  td.append(b);
});

// Archive / Unarchive on a finished item.
PIPE_HOOKS.item.push((td, { pid, item, extras }) => {
  const st = pipeStatusOf(extras);
  if (!st.finished.includes(item.id)) return;
  const on = st.archived.has(item.id);
  const b = h("button", "pipe-arch-btn", on ? "Unarchive" : "Archive");
  b.title = on ? "Show this item on the board again" : "Hide this finished item from the board (search still finds it)";
  b.onclick = (e) => { e.stopPropagation(); b.disabled = true; pipeArchive(pid, [item.id], !on); };
  td.append(b);
});

// Rows of archived items get .pipe-archived; "Archive finished (n)" and "n archived · show".
PIPE_HOOKS.page.push((bar, { pid, one, page }) => {
  const st = pipeStatusOf(one?.extras);
  const wrap = $(".pipe-wrap", page);
  if (!wrap) return;
  for (const tr of wrap.querySelectorAll("tr[data-item]")) tr.classList.toggle("pipe-archived", st.archived.has(tr.dataset.item));
  const todo = st.finished.filter((id) => !st.archived.has(id));
  const box = h("span", "pipe-arch");
  if (todo.length) {
    const b = h("button", null, `Archive finished (${todo.length})`);
    b.title = "Hide every finished item from the board (search still finds them)";
    b.onclick = () => { b.disabled = true; pipeArchive(pid, todo, true); };
    box.append(b);
  }
  if (st.archived.size) {
    // The choice is kept with the board's filters (pipe_board.js), so a filter change or a
    // live refresh keeps it; pipeShowArch sets the class, the label follows it.
    const f = pipeFilterOf(`${S.pipe.ws}|${pid}`);
    const show = h("button", "pipe-arch-show");
    const label = () => { show.textContent = `${st.archived.size} archived · ${pipeShowArch(wrap, f) ? "hide" : "show"}`; };
    show.onclick = () => { f.showArch = !f.showArch; label(); };
    label();
    box.append(show);
  }
  if (box.childNodes.length) bar.append(box);
});
