"use strict";

// Content pipeline board, the output-folder watch (P3); may stay near-empty, wave-4 Slice 2 (docs/pipeline-wave4-plan.md).
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, no HTML sinks.

// "found in folder": outputs the app added from the stage's output_dir (extras.watch, display only).
PIPE_HOOKS.cell.push((td, { item, stage, extras }) => {
  const found = extras?.watch?.[item?.id]?.[stage?.id];
  if (!Array.isArray(found) || !found.length) return;
  const mark = document.createElement("span");
  mark.className = "pipe-watch-mark";
  mark.textContent = `${found.length} found in folder`;
  mark.title = `Added by the app from the stage's folder:\n${found.join("\n")}`;
  td.append(mark);
});
