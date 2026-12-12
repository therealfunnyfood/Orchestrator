"use strict";
// The Brain tab: the notes the orchestrator keeps (workspace and central), read-only here,
// plus Pin, "commit to git", "Open in Obsidian" and "Compress lessons". Note text is only ever set as text
// (textContent / text nodes), never as HTML. Built by makeBrain(env) so a test can run it on a
// tiny fake document: env = { doc, ipc(op, body), fail(err), running(), workspace() }; reads and
// actions are all window IPC; running() and workspace() read the app state (compress_running, workspace).
(function (root) {
  const LINK = /\[\[([^\[\]\n]{1,120})\]\]/g;

  // The one element builder here: text only ever as textContent.
  function mk(doc, tag, cls, text) {
    const e = doc.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  }

  // The note body as elements: plain text and links to notes that exist; a link to a note that
  // doesn't exist stays plain text.
  function bodyParts(doc, text, titles, open) {
    const out = [];
    const el = (cls, t) => mk(doc, "span", cls, t);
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

  // Who can read a note: "shared" notes reach every agent; anything else counts as orchestrator-only.
  const visLabel = (v) => (v === "shared" ? "shared" : "orchestrator-only");

  // "Compress lessons" (window only, IPC lessons_compress), shared by the Brain tab and the
  // lessons card in Needs you (brain_tidy.js): one cheap thread reads that Brain's lessons and
  // proposes one card; nothing changes until the user applies it. "Running" comes from the app
  // state (env.running(): the Brains with a run going), so it clears when the run ends or
  // fails; memo[Brain] keeps only this click: { busy } while it waits, { started } until the
  // next state, { error } when the app refused (also sent to fail, a toast). ws: the card's
  // workspace (omitted: the window's, env.workspace()).
  const LIVE = new Set();
  const norm = (k) => String(k).replace(/\\/g, "/").toLowerCase();
  function compressButton(env, memo, scope, ws) {
    const { doc, ipc, fail } = env;
    const key = scope === "central" ? "central" : "ws:" + (ws || (env.workspace ? env.workspace() : "") || "");
    const box = mk(doc, "span", "brain-compress");
    const render = () => {
      const c = memo[key] || {};
      const running = c.started || (env.running ? env.running() : []).some((k) => norm(k) === norm(key));
      box.textContent = "";
      const b = mk(doc, "button", "btn", c.busy ? "Starting..." : running ? "Compress lessons: running" : "Compress lessons");
      b.title = "One cheap thread proposes shorter lessons as a card in Needs you; nothing changes until you apply it, and Undo puts it back";
      b.disabled = !!(c.busy || running);
      b.onclick = async () => {
        memo[key] = { busy: true };
        render();
        try {
          const r = await ipc("lessons_compress", ws ? { scope, ws } : { scope });
          memo[key] = { started: (r && r.thread) || "started" };
        } catch (e) {
          memo[key] = { error: String((e && e.message) || e) };
          fail(e);
        }
        render();
      };
      box.append(b);
      if (running) box.append(mk(doc, "span", "sub", " A thread is reading the lessons; its card will wait in Needs you."));
      else if (c.error) box.append(mk(doc, "span", "sub brain-compress-err", ` Not started: ${c.error}`));
    };
    render();
    LIVE.add({ box, memo, key, render });
    return box;
  }

  // After each app state: the state is now what says "running"; redraw every button on screen
  // (and forget the ones no longer on screen).
  function compressRefresh() {
    for (const x of [...LIVE]) {
      if (x.box.isConnected === false) { LIVE.delete(x); continue; }
      if (x.memo[x.key] && x.memo[x.key].started) delete x.memo[x.key];
      x.render();
    }
  }

  function makeBrain(env) {
    const { doc, ipc, fail } = env;
    // compress: the "Compress lessons" button's state by Brain (compressButton).
    const st = { scope: "ws", list: null, rel: null, note: null, want: null, compress: {} };
    let pane = null;
    const h = (tag, cls, text) => mk(doc, tag, cls, text);

    async function loadList() {
      try { st.list = await ipc("brain_list", { scope: st.scope }); } catch (e) { st.list = null; fail(e); }
      if (!st.list || !st.list.notes.some((n) => n.rel === st.rel)) { st.rel = null; st.note = null; }
      const want = st.want;
      st.want = null;
      if (want && st.list && st.list.notes.some((n) => n.rel === want)) return openNote(want);
      draw();
    }
    async function openNote(rel) {
      st.rel = rel;
      try { st.note = await ipc("brain_note", { scope: st.scope, rel }); } catch (e) { st.note = null; fail(e); }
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
      bar.append(compressButton(env, st.compress, st.scope));
      {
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
        row.append(h("span", "brain-pin", n.pinned ? "\u{1F4CC} " : ""), h("span", "brain-title", n.title), h("span", "brain-kind", n.kind), h("span", "brain-vis", visLabel(n.visibility)));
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
      {
        const o = h("button", "btn", "Open in Obsidian");
        o.onclick = () => act("brain_open", { scope: st.scope, rel: n.rel });
        head.append(o);
      }
      box.append(head);
      box.append(h("div", "sub", [n.kind, visLabel(n.visibility), n.updated ? "updated " + n.updated : "", (n.tags || []).join(", ")].filter(Boolean).join(" · ")));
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

    // select(scope, rel): open that note on the next mount (the Brief tab's "Open in Brain tab").
    return { mount(p) { pane = p; draw(); loadList(); }, select(scope, rel) { st.scope = scope; st.rel = null; st.note = null; st.want = rel; } };
  }

  root.makeBrain = makeBrain;
  root.compressButton = compressButton;
  root.compressRefresh = compressRefresh;
  if (typeof module !== "undefined") module.exports = { makeBrain, bodyParts, compressButton, compressRefresh };
})(typeof window !== "undefined" ? window : globalThis);
