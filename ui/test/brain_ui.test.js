"use strict";
// Headless test of the Brain tab (ui/brain.js) on a tiny fake document. Run:
//   node ui/test/brain_ui.test.js
const assert = require("assert");
const { makeBrain } = require("../brain.js");

let failures = 0;
const test = async (name, fn) => { try { await fn(); console.log("ok   " + name); } catch (e) { failures++; console.log("FAIL " + name + "\n     " + e.message); } };

// A minimal DOM: elements with children, textContent and an innerHTML that records misuse.
class El {
  constructor(tag) { this.tag = tag; this.children = []; this._text = ""; this.className = ""; this.html = null; }
  set textContent(t) { this._text = String(t); this.children = []; }
  get textContent() { return this._text + this.children.map((c) => c.textContent).join(""); }
  set innerHTML(t) { this.html = String(t); }
  append(...c) { this.children.push(...c); }
  all() { return [this, ...this.children.flatMap((c) => c.all())]; }
}
const doc = { createElement: (t) => new El(t) };
const flush = () => new Promise((r) => setImmediate(r));
const find = (root, pred) => root.all().filter(pred);

const NOTES = [
  { rel: "facts/alpha.md", title: "Alpha", kind: "fact", tags: [], pinned: true, updated: "2026-12-01" },
  { rel: "facts/beta.md", title: "Beta", kind: "fact", tags: ["x"], pinned: false, updated: "2026-12-02" },
];
function env(bodies) {
  const calls = { api: [], ipc: [] };
  return {
    calls,
    env: {
      doc,
      api: async (p) => { calls.api.push(p); return p.startsWith("/api/brain/list") ? { scope: "ws", notes: NOTES, commit: false, obsidian: true } : { ...NOTES[0], body: bodies[p.match(/rel=([^&]+)/)[1]] || "" }; },
      ipc: async (op, body) => { calls.ipc.push([op, body]); return { ok: true }; },
      fail: (e) => { throw e; },
    },
  };
}

(async () => {
  await test("list renders both notes, pinned first as given, scope switch reloads", async () => {
    const e = env({}); const pane = new El("div"); const b = makeBrain(e.env);
    b.mount(pane); await flush();
    const titles = find(pane, (x) => x.className === "brain-title").map((x) => x.textContent);
    assert.deepStrictEqual(titles, ["Alpha", "Beta"]);
    assert(e.calls.api[0].includes("scope=ws"));
    find(pane, (x) => x.tag === "button" && x.textContent === "Central")[0].onclick(); await flush();
    assert(e.calls.api.some((p) => p.includes("scope=central")));
  });

  await test("a body with <img onerror> stays text and never reaches innerHTML", async () => {
    const evil = '<img src=x onerror="alert(1)"> and <script>x()</script>';
    const e = env({ "facts%2Falpha.md": evil }); const pane = new El("div"); const b = makeBrain(e.env);
    b.mount(pane); await flush();
    find(pane, (x) => x.className.startsWith("brain-row"))[0].onclick(); await flush();
    const body = find(pane, (x) => x.className === "brain-body")[0];
    assert.strictEqual(body.textContent, evil);
    assert(pane.all().every((x) => x.html === null), "no element may have innerHTML set");
    assert(pane.all().every((x) => x.tag !== "img" && x.tag !== "script"));
  });

  await test("a wikilink to an existing note is a link; a missing one is plain text", async () => {
    const e = env({ "facts%2Falpha.md": "see [[Beta]] and [[Nope]]" }); const pane = new El("div"); const b = makeBrain(e.env);
    b.mount(pane); await flush();
    find(pane, (x) => x.className.startsWith("brain-row"))[0].onclick(); await flush();
    const links = find(pane, (x) => x.className === "lnk");
    assert.deepStrictEqual(links.map((x) => x.textContent), ["Beta"]);
    assert.strictEqual(find(pane, (x) => x.className === "brain-body")[0].textContent, "see Beta and [[Nope]]");
    links[0].onclick(); await flush();
    assert(e.calls.api.some((p) => p.includes("note") && p.includes("beta.md")));
  });

  await test("Pin and Obsidian go over IPC with the scope and rel; nothing opens on its own", async () => {
    const e = env({}); const pane = new El("div"); const b = makeBrain(e.env);
    b.mount(pane); await flush();
    assert.strictEqual(e.calls.ipc.length, 0, "mounting must not call IPC");
    find(pane, (x) => x.className.startsWith("brain-row"))[0].onclick(); await flush();
    find(pane, (x) => x.tag === "button" && x.textContent === "Unpin")[0].onclick(); await flush();
    find(pane, (x) => x.tag === "button" && x.textContent === "Open in Obsidian")[1].onclick(); await flush();
    assert.deepStrictEqual(e.calls.ipc.map((c) => c[0]), ["brain_pin", "brain_open"]);
    assert.deepStrictEqual(e.calls.ipc[0][1], { scope: "ws", rel: "facts/alpha.md", pinned: false });
  });

  console.log(failures ? failures + " failed" : "all passed");
  process.exit(failures ? 1 : 0);
})();
