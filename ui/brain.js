"use strict";
// The Brain tab: the notes the orchestrator keeps (workspace and central), read-only here,
// plus Pin, "commit to git" and "Open in Obsidian". Note text is only ever set as text
// (textContent / text nodes), never as HTML. Built by makeBrain(env) so a test can run it on a
// tiny fake document: env = { doc, api(path), ipc(op, body), fail(err) }.
(function (root) {
  const LINK = /\[\[([^\[\]\n]{1,120})\]\]/g;

  // The note body as elements: plain text and links to notes that exist; a link to a note that
  // doesn't exist stays plain text.
  function bodyParts(doc, text, titles, open) {
    const out = [];
    const el = (cls, t) => { const e = doc.createElement("span"); if (cls) e.className = cls; e.textContent = t; return e; };
    let last = 0, m;
    LINK.lastIndex = 0;
    while ((m = LINK.exec(text))) {
      if (m.index > last) out.push(el("", text.slice(last, m.index)));
      const target = titles.get(m[1].trim().toLowerCase());
      if (target) {
        const a = el("lnk", m[1]);
        a.onclick = () => open(target);
        out.push(a);
      } else out.push(el("", m[0]));
      last = m.index + m[0].length;
    }
    if (last < text.length) out.push(el("", text.slice(last)));
    return out;
  }

  function makeBrain(env) {
    const { doc, api, ipc, fail } = env;
    const st = { scope: "ws", list: null, rel: null, note: null };
    let pane = null;
    const h = (tag, cls, text) => {
      const e = doc.createElement(tag);
      if (cls) e.className = cls;
      if (text != null) e.textContent = text;
      return e;
    };
    const q = (o) => Object.keys(o).map((k) => k + "=" + encodeURIComponent(o[k])).join("&");

    async function loadList() {
      try { st.list = await api("/api/brain/list?" + q({ scope: st.scope })); } catch (e) { st.list = null; fail(e); }
      if (!st.list || !st.list.notes.some((n) => n.rel === st.rel)) { st.rel = null; st.note = null; }
      draw();
    }
    async function openNote(rel) {
      st.rel = rel;
      try { st.note = await api("/api/brain/note?" + q({ scope: st.scope, rel })); } catch (e) { st.note = null; fail(e); }
      draw();
    }
    const act = async (op, body) => { try { await ipc(op, body); } catch (e) { fail(e); return false; } return true; };

    function header() {
      const bar = h("div", "brain-bar");
      const seg = h("div", "seg");
      for (const [id, label] of [["ws", "Workspace"], ["central", "Central"]]) {
        const b = h("button", st.scope === id ? "on" : "", label);
        b.onclick = () => { st.scope = id; st.rel = null; st.note = null; loadList(); };
        seg.append(b);
      }
      bar.append(seg);
      if (st.scope === "ws" && st.list) {
        const l = h("label", "brain-commit");
        const cb = h("input");
        cb.type = "checkbox";
        cb.checked = !!st.list.commit;
        cb.onchange = async () => { await act("brain_commit", { on: cb.checked }); loadList(); };
        l.append(cb, h("span", null, " Commit this workspace's Brain to git"));
        bar.append(l);
      }
      bar.append(h("span", "sp"));
      if (st.list && st.list.obsidian) {
        const o = h("button", "btn", "Open in Obsidian");
        o.title = "Open this Brain folder as an Obsidian vault";
        o.onclick = () => act("brain_open", { scope: st.scope });
        bar.append(o);
      }
      return bar;
    }

    function listView() {
      const box = h("div", "brain-list");
      const notes = st.list ? st.list.notes : [];
      if (!notes.length) box.append(h("div", "sub", st.list ? "No notes yet." : "Loading..."));
      for (const n of notes) {
        const row = h("div", "brain-row" + (n.rel === st.rel ? " on" : ""));
        row.append(h("span", "brain-pin", n.pinned ? "\u{1F4CC} " : ""), h("span", "brain-title", n.title), h("span", "brain-kind", n.kind));
        row.onclick = () => openNote(n.rel);
        box.append(row);
      }
      return box;
    }

    function noteView() {
      const box = h("div", "brain-note");
      const n = st.note;
      if (!n) { box.append(h("div", "sub", "Pick a note.")); return box; }
      const head = h("div", "brain-head");
      head.append(h("h2", null, n.title));
      const pin = h("button", "btn", n.pinned ? "Unpin" : "Pin");
      pin.onclick = async () => { if (await act("brain_pin", { scope: st.scope, rel: n.rel, pinned: !n.pinned })) { await loadList(); openNote(n.rel); } };
      head.append(pin);
      if (st.list && st.list.obsidian) {
        const o = h("button", "btn", "Open in Obsidian");
        o.onclick = () => act("brain_open", { scope: st.scope, rel: n.rel });
        head.append(o);
      }
      box.append(head);
      box.append(h("div", "sub", [n.kind, n.updated ? "updated " + n.updated : "", (n.tags || []).join(", ")].filter(Boolean).join(" · ")));
      const titles = new Map((st.list ? st.list.notes : []).map((x) => [x.title.toLowerCase(), x.rel]));
      const body = h("div", "brain-body");
      for (const p of bodyParts(doc, n.body || "", titles, openNote)) body.append(p);
      box.append(body);
      return box;
    }

    function draw() {
      if (!pane) return;
      pane.textContent = "";
      const page = h("div", "page brain-page");
      page.append(h("h1", null, "Brain"), header());
      const cols = h("div", "brain-cols");
      cols.append(listView(), noteView());
      page.append(cols);
      pane.append(page);
    }

    return { mount(p) { pane = p; draw(); loadList(); }, state: st };
  }

  root.makeBrain = makeBrain;
  root.brainBodyParts = bodyParts;
  if (typeof module !== "undefined") module.exports = { makeBrain, bodyParts };
})(typeof window !== "undefined" ? window : globalThis);
