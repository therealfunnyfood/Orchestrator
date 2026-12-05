"use strict";

// Content pipeline board, starter templates (P4), wave-4 Slice 4 (docs/pipeline-wave4-plan.md).
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, no HTML sinks.
// The templates are the app's own fixed list (op "pipeline_template", window only); a template
// only creates a new pipeline: an id that is taken is refused by the app, never merged.

// Kept across live refreshes of the board: the open form, what was typed, the list.
const PIPE_START = { open: false, template: "", title: "", id: "", idTyped: false, list: null };

// "My Shorts!" -> "my-shorts" (the app checks the id again: a-z, 0-9 and -, 1-64).
const pipeStartId = (s) => String(s).toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 64).replace(/-+$/, "");

function pipeStartForm() {
  const box = h("div", "pipe-start");
  const fill = (list) => {
    box.textContent = "";
    if (!list.length) { box.append(h("div", "sub", "No templates.")); return; }
    if (!list.some((t) => t.id === PIPE_START.template)) PIPE_START.template = list[0].id;
    const pick = h("select");
    for (const t of list) {
      const o = h("option", null, t.title);
      o.value = t.id;
      pick.append(o);
    }
    pick.value = PIPE_START.template;
    const stages = h("div", "pipe-dim pipe-start-stages");
    const showStages = () => {
      const t = list.find((x) => x.id === pick.value);
      stages.textContent = t ? (t.stages || []).join(" → ") : "";
    };
    pick.onchange = () => { PIPE_START.template = pick.value; showStages(); };
    showStages();
    const title = h("input");
    title.placeholder = "Name, e.g. Weekly shorts";
    title.maxLength = 200;
    title.value = PIPE_START.title;
    const id = h("input");
    id.placeholder = "id, e.g. weekly-shorts";
    id.maxLength = 64;
    id.value = PIPE_START.id;
    title.oninput = () => {
      PIPE_START.title = title.value;
      if (!PIPE_START.idTyped) { PIPE_START.id = pipeStartId(title.value); id.value = PIPE_START.id; }
    };
    id.oninput = () => { PIPE_START.id = id.value; PIPE_START.idTyped = id.value !== ""; };
    const go = h("button", "btn primary", "Create");
    const msg = h("div", "pipe-warn");
    go.onclick = () => {
      go.disabled = true;
      msg.textContent = "";
      ipcCall("pipeline_template", { template: pick.value, pipeline: id.value.trim(), title: title.value.trim() })
        .then((r) => {
          Object.assign(PIPE_START, { open: false, title: "", id: "", idTyped: false });
          S.pipe.id = r.pipeline;
          toast(`Created pipeline ${r.pipeline}`);
          renderPipelines();
        })
        .catch((e) => { msg.textContent = e.message; go.disabled = false; });
    };
    const row = h("div", "pipe-start-row");
    row.append(pick, title, id, go);
    box.append(row, stages, msg);
  };
  if (PIPE_START.list) fill(PIPE_START.list);
  else {
    box.append(h("div", "sub", "Loading templates…"));
    ipcCall("pipeline_template", {})
      .then((r) => { PIPE_START.list = Array.isArray(r.templates) ? r.templates : []; fill(PIPE_START.list); })
      .catch((e) => { box.textContent = ""; box.append(h("div", "pipe-warn", e.message)); });
  }
  return box;
}

// No pipeline yet: offer the templates right on the empty page.
PIPE_HOOKS.empty.push((page) => {
  page.append(h("h2", null, "Start from a template"), pipeStartForm());
});

// A pipeline is shown: "New from template" in the bar opens the same form under it.
PIPE_HOOKS.page.push((bar) => {
  const b = h("button", "btn", "New from template");
  let form = null;
  const show = () => { form = pipeStartForm(); bar.after(form); };
  b.onclick = () => {
    PIPE_START.open = !PIPE_START.open;
    if (PIPE_START.open) show(); else { form?.remove(); form = null; }
  };
  bar.append(b);
  if (PIPE_START.open) show();
});
