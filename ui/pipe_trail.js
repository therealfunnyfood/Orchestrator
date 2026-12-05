"use strict";

// Content pipeline board, the handoff trail (P23), wave-4 Slice 5 (docs/pipeline-wave4-plan.md).
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, no HTML sinks.

// What a status change says (the app's words; anything else shows as its checked status word).
const PIPE_TRAIL_WORDS = { working: "started", review: "ready for review", done: "done", redo: "sent back for a redo",
  failed: "failed", skipped: "skipped", todo: "back to to-do" };
const PIPE_TRAIL_VERDICTS = { approved: "you approved", redo: "you asked for a redo of", picked: "you picked a take of" };

function pipeTrailEvent(e) {
  if (e.verdict) return `${PIPE_TRAIL_VERDICTS[e.verdict] || `you decided (${e.verdict}) on`} ${e.stage}${e.source ? ` (${e.source})` : ""}`;
  return `${e.stage} ${PIPE_TRAIL_WORDS[e.status] || e.status}${e.agent ? ` by ${e.agent}` : ""}`;
}

// "Handoffs" in the timeline card: the app's own record of this item's status changes and the
// user's decisions, oldest first. A stage done followed by the next stage starting is one line.
PIPE_HOOKS.card.push((card, { item, one }) => {
  const ev = one?.extras?.trail?.[item?.id];
  if (!Array.isArray(ev) || !ev.length) return;
  const box = h("div", "pipe-trail");
  box.append(h("b", null, "Handoffs"));
  const ol = h("ol", "pipe-trail-list");
  let prev = null;
  for (let i = 0; i < ev.length; i++) {
    const e = ev[i];
    let text = pipeTrailEvent(e);
    // The time since the line before, or within a handoff, from done to the next start.
    let from = prev, last = e;
    const next = ev[i + 1];
    if (e.status === "done" && next?.status === "working" && next.stage !== e.stage) {
      text += ` → ${pipeTrailEvent(next)}`;
      from = e;
      last = next;
      i++;
    }
    if (from && Number.isFinite(last.at - from.at)) text += ` · ${pipeDur(last.at - from.at)} later`;
    const li = h("li", null, text);
    if (Number.isFinite(e.at)) li.title = new Date(e.at * 1000).toLocaleString();
    ol.append(li);
    prev = last;
  }
  box.append(ol, h("div", "pipe-dim", "Recorded by the app while it runs: changes while it was closed aren't listed."));
  card.append(box);
});
