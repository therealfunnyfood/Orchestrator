"use strict";

// Content pipeline board, open folder (P28) and report export (P29), wave-4 Slice 3 (docs/pipeline-wave4-plan.md).
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, no HTML sinks.
// Both ops are the window's own (ipcCall, sealed in the app): never the HTTP API.

// "Open folder" on a cell whose stage has an output_dir: the app checks the folder and opens
// it in Explorer, only on this click.
PIPE_HOOKS.cell.push((td, { pid, item, stage }) => {
  if (!stage?.output_dir) return;
  const b = h("button", "btn sm pipe-open-folder", "Open folder");
  b.title = "Open this stage's output folder in Explorer";
  b.onclick = async (ev) => {
    ev.stopPropagation();
    try { await ipcCall("pipeline_open_folder", { pipeline: pid, item: item.id, stage: stage.id }); }
    catch (e) { toast(e.message, true); }
  };
  td.append(b);
});

// "Report" on an item: the app builds the markdown; shown as text in the board's preview box,
// with Copy and "Save to workspace" (.orchestrator/pipelines/reports/<pipeline>/<item>.md).
PIPE_HOOKS.item.push((td, { pid, item, preview }) => {
  const b = h("button", "btn sm pipe-report", "Report");
  b.title = "This item's report as markdown";
  b.onclick = async (ev) => {
    ev.stopPropagation();
    let r;
    try { r = await ipcCall("pipeline_report", { pipeline: pid, item: item.id, save: false }); }
    catch (e) { return toast(e.message, true); }
    pipePreviewHead(preview, `${item.id} · report`);
    const bar = h("div", "pipe-export-bar");
    const copy = h("button", "btn sm", "Copy");
    copy.onclick = async () => { if (await copyText(r.markdown)) toast("copied"); };
    const save = h("button", "btn sm", "Save to workspace");
    const where = h("span", "pipe-dim mono");
    save.onclick = async () => {
      try {
        const s = await ipcCall("pipeline_report", { pipeline: pid, item: item.id, save: true });
        where.textContent = `saved: ${s.path}`;
      } catch (e) { toast(e.message, true); }
    };
    bar.append(copy, save, where);
    preview.append(bar, h("pre", "pipe-text pipe-report-text", r.markdown));
    preview.scrollIntoView({ block: "nearest" });
  };
  td.append(b);
});
