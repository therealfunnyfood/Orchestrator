"use strict";
// The Brain tidy card in Needs you: each proposed change as a before / after diff with a tick box.
// Nothing is ticked at first. "Apply ticked" sends the ticked items' hashes over window IPC
// (op brain_tidy_apply); "Decline all" dismisses the card. Every note text here is agent-written
// or from a note file, so it is only ever set with textContent, never as HTML.
// Built by makeBrainTidy(env) so a test can run it on a tiny fake document:
// env = { doc, ipc(op, body) -> Promise, fail(err), dismiss(v), after() }.
// Also the lessons card's (D4, a heads-up with brain_tidy.lessons_over) "Compress lessons"
// button: the Brain tab's own (compressButton in brain.js, loaded first).
(function (root) {
  const shared = () => root.compressButton ? root : require("./brain.js");
  // The lessons card's button state by Brain, across Needs-pane redraws.
  const memo = {};
  const OP_TEXT = {
    merge: "Merge into the first note, archive the rest",
    archive: "Move to the archive (kept on disk, out of every prompt)",
    edit: "Rewrite the note",
    split: "Shorten the note and move the rest to new notes",
    unpin: "Unpin (stays a note, no longer in every prompt)",
    pin: "Pin (first in its section of every prompt)",
    tighten: "Shorter wording, every rule sentence kept (the original goes to the archive)",
    gist: "Show only the title and this gist in the prompt (the full text stays in the note and in search)",
  };

  function makeBrainTidy(env) {
    const { doc, ipc, fail } = env;
    const h = (tag, cls, text) => {
      const e = doc.createElement(tag);
      if (cls) e.className = cls;
      if (text != null) e.textContent = text;
      return e;
    };
    const pre = (cls, label, text) => {
      const b = h("div", cls);
      b.append(h("div", "sub", label), h("pre", "mono", text));
      return b;
    };

    function itemView(it, ticked, onTick) {
      const box = h("div", "bt-item");
      const head = h("label", "bt-head");
      const cb = h("input", "bt-tick");
      cb.type = "checkbox";
      cb.checked = ticked.has(it.hash);
      cb.onchange = () => { if (cb.checked) ticked.add(it.hash); else ticked.delete(it.hash); onTick(); };
      head.append(cb, h("b", "bt-op", it.op), h("span", null, " " + (it.notes || []).join(", ")));
      box.append(head, h("div", "sub bt-what", OP_TEXT[it.op] || it.op), h("div", "nd-why bt-reason", "Why: " + (it.reason || "")));
      if (it.keeps_pinned) box.append(h("div", "sub bt-pinned", "The merged note stays pinned (one of these notes is)."));
      const diff = h("div", "bt-diff");
      for (const o of it.old || []) diff.append(pre("bt-before", "Now: " + (o.title || o.rel), o.body || ""));
      if (it.new_body != null) diff.append(pre("bt-after", it.op === "merge" ? "After merging" : "After", it.new_body));
      for (const p of it.parts || []) diff.append(pre("bt-after bt-part", "New note: " + p.title, p.body));
      box.append(diff);
      return box;
    }

    // v: the Needs-you entry (kind brain_tidy). The list carries no note text: the diff comes from the
    // window-only op brain_tidy_diff (redacted), fetched when the card is built.
    function card(v) {
      const ticked = new Set();
      const box = h("div", "bt-card");
      const list = h("div", "bt-items");
      const apply = h("button", "btn primary", "Apply ticked (0)");
      const decline = h("button", "btn quiet", "Decline all");
      const sync = () => { apply.textContent = "Apply ticked (" + ticked.size + ")"; apply.disabled = ticked.size === 0; };
      box.append(h("div", "sub", "Nothing changes until you tick changes and apply them. Anything you leave unticked is not proposed again."));
      box.append(list);
      list.append(h("div", "sub", "Loading the changes…"));
      ipc("brain_tidy_diff", { id: v.id }).then((d) => {
        list.textContent = "";
        for (const it of (d && d.items) || []) list.append(itemView(it, ticked, sync));
      }, (e) => { list.textContent = ""; list.append(h("div", "sub", "Couldn't load the changes.")); fail(e); });
      apply.onclick = async () => {
        if (!ticked.size) return;
        apply.disabled = true;
        try { await ipc("brain_tidy_apply", { id: v.id, ticked: [...ticked] }); } catch (e) { fail(e); }
        if (env.after) env.after();
      };
      decline.onclick = () => { if (env.dismiss) env.dismiss(v); };
      const acts = h("div", "nd-acts");
      acts.append(apply, decline);
      box.append(acts);
      sync();
      return box;
    }

    // The lessons card's "Compress lessons", for the card's own Brain and workspace.
    const compress = (v) => shared().compressButton(env, memo, (v.brain_tidy && v.brain_tidy.scope) || "ws", v.ws);

    return { card, compress };
  }

  root.makeBrainTidy = makeBrainTidy;
  if (typeof module !== "undefined") module.exports = { makeBrainTidy };
})(typeof window !== "undefined" ? window : globalThis);
