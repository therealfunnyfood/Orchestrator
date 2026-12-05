"use strict";

// Content pipeline board, compare (P12 compare with the previous take, docs/pipeline-wave3-plan.md
// Slice 2). Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, never parsed as HTML.
// Display only: nothing here decides anything. The previous take loads through the checked
// /api/pipelines/{id}/take endpoint, the current file through /api/pipelines/{id}/file.

const PIPE_DIFF_MAX = 2000; // lines a side; past it the two texts show side by side

function pipeCompareUrl(route, pid, item, stage, path) {
  const q = new URLSearchParams({ t: ORCH.token, item, stage, path });
  return `/api/pipelines/${encodeURIComponent(pid)}/${route}?${q}`;
}

// The line diff of a and b (arrays of lines) by longest common subsequence: [[op, line]] with op
// " " (both), "-" (previous only) or "+" (now only).
function pipeLineDiff(a, b) {
  const n = a.length, m = b.length, w = m + 1;
  const L = new Uint16Array((n + 1) * w);
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      L[i * w + j] = a[i] === b[j] ? L[(i + 1) * w + j + 1] + 1 : Math.max(L[(i + 1) * w + j], L[i * w + j + 1]);
    }
  }
  const out = [];
  let i = 0, j = 0;
  while (i < n && j < m) {
    if (a[i] === b[j]) { out.push([" ", a[i]]); i++; j++; }
    else if (L[(i + 1) * w + j] >= L[i * w + j + 1]) out.push(["-", a[i++]]);
    else out.push(["+", b[j++]]);
  }
  while (i < n) out.push(["-", a[i++]]);
  while (j < m) out.push(["+", b[j++]]);
  return out;
}

const pipeText = async (url) => {
  const r = await fetch(url);
  if (!r.ok) throw new Error("refused");
  return r.text();
};

// One output: previous | now, images side by side, text as a line diff.
function pipeCompareOne(pid, item, stage, path, listed) {
  const box = h("div", "pipe-cmp-one");
  box.append(h("div", "mono pipe-cmp-path", path));
  const ext = (String(path).match(/\.([A-Za-z0-9]+)$/)?.[1] || "").toLowerCase();
  const prevUrl = pipeCompareUrl("take", pid, item, stage, path);
  const nowUrl = listed ? pipeCompareUrl("file", pid, item, stage, path) : null;
  const refused = (what) => h("div", "sub", `Can't show the ${what}: it's missing, changed on disk, or failed the app's safety checks.`);
  if (PIPE_IMG.includes(ext)) {
    const row = h("div", "pipe-cmp-row");
    for (const [label, url] of [["previous", prevUrl], ["now", nowUrl]]) {
      const col = h("div", "pipe-cmp-col");
      col.append(h("div", "pipe-dim", label));
      if (url) {
        const img = h("img");
        img.alt = `${label}: ${path}`;
        img.onerror = () => img.replaceWith(refused(label + " image"));
        img.src = url;
        col.append(img);
      } else col.append(h("div", "sub", "No longer an output of this stage."));
      row.append(col);
    }
    box.append(row);
  } else if (PIPE_TEXT.includes(ext)) {
    const body = h("div", "sub", "Loading…");
    box.append(body);
    Promise.all([pipeText(prevUrl).catch(() => null), nowUrl ? pipeText(nowUrl).catch(() => null) : Promise.resolve("")]).then(([prev, now]) => {
      if (prev == null) return body.replaceWith(refused("previous take"));
      if (now == null) return body.replaceWith(refused("current file"));
      const a = prev.split(/\r?\n/), b = now.split(/\r?\n/);
      if (a.length > PIPE_DIFF_MAX || b.length > PIPE_DIFF_MAX) {
        const row = h("div", "pipe-cmp-row");
        for (const [label, t] of [["previous", prev], ["now", now]]) {
          const col = h("div", "pipe-cmp-col");
          col.append(h("div", "pipe-dim", label), h("pre", "pipe-text", t));
          row.append(col);
        }
        return body.replaceWith(row);
      }
      const pre = h("pre", "pipe-text pipe-diff");
      for (const [op, line] of pipeLineDiff(a, b)) {
        pre.append(h("div", "pipe-diff-" + ({ " ": "same", "-": "del", "+": "add" })[op], `${op} ${line}`));
      }
      body.replaceWith(pre);
    });
  }
  return box;
}

function pipeCompare(preview, pid, item, stage, take, outputs) {
  preview.textContent = "";
  preview.classList.remove("hidden");
  const head = h("div", "pipe-preview-h");
  const close = h("button", "btn sm", "Close");
  close.onclick = () => { preview.textContent = ""; preview.classList.add("hidden"); };
  const when = take.at ? ` · kept ${new Date(take.at * 1000).toLocaleString()}` : "";
  head.append(h("span", "mono", `${item} · ${stage} · previous take | now${when}`), close);
  preview.append(head);
  for (const p of take.paths || []) preview.append(pipeCompareOne(pid, item, stage, p, outputs.includes(p)));
  if (take.not_kept?.length) preview.append(h("div", "sub", `Not kept (audio and video aren't): ${take.not_kept.join(", ")}`));
  preview.scrollIntoView({ block: "nearest" });
}

PIPE_HOOKS.cell.push((td, { pid, item, stage, st, extras, preview }) => {
  const take = extras?.takes?.[`${item.id}/${stage.id}`];
  if (!take || !st) return;
  const b = h("button", "pipe-file pipe-cmp-btn", "Compare with previous take");
  b.onclick = () => pipeCompare(preview, pid, item.id, stage.id, take, st.outputs || []);
  td.append(b);
});
