"use strict";
// Headless test of the Brain tab (ui/brain.js) on a tiny fake document. Run:
//   node ui/test/brain_ui.test.js
const assert = require("assert");
const { makeBrain, compressRefresh } = require("../brain.js");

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
  { rel: "facts/alpha.md", title: "Alpha", kind: "fact", tags: [], pinned: true, updated: "2026-12-01", visibility: "shared" },
  { rel: "facts/beta.md", title: "Beta", kind: "fact", tags: ["x"], pinned: false, updated: "2026-12-02", visibility: "orchestrator" },
];
function env(bodies) {
  const calls = { ipc: [] };
  return {
    calls,
    env: {
      doc,
      ipc: async (op, body) => {
        calls.ipc.push([op, body]);
        if (op === "brain_list") return { scope: body.scope, notes: NOTES, commit: false };
        if (op === "brain_note") return { ...NOTES.find((n) => n.rel === body.rel), body: bodies[body.rel] || "" };
        return { ok: true };
      },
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
    assert(e.calls.ipc[0][0] === "brain_list" && e.calls.ipc[0][1].scope === "ws");
    find(pane, (x) => x.tag === "button" && x.textContent === "Central")[0].onclick(); await flush();
    assert(e.calls.ipc.some((c) => c[0] === "brain_list" && c[1].scope === "central"));
  });

  await test("a body with <img onerror> stays text and never reaches innerHTML", async () => {
    const evil = '<img src=x onerror="alert(1)"> and <script>x()</script>';
    const e = env({ "facts/alpha.md": evil }); const pane = new El("div"); const b = makeBrain(e.env);
    b.mount(pane); await flush();
    find(pane, (x) => x.className.startsWith("brain-row"))[0].onclick(); await flush();
    const body = find(pane, (x) => x.className === "brain-body")[0];
    assert.strictEqual(body.textContent, evil);
    assert(pane.all().every((x) => x.html === null), "no element may have innerHTML set");
    assert(pane.all().every((x) => x.tag !== "img" && x.tag !== "script"));
  });

  await test("a wikilink to an existing note is a link; a missing one is plain text", async () => {
    const e = env({ "facts/alpha.md": "see [[Beta]] and [[Nope]]" }); const pane = new El("div"); const b = makeBrain(e.env);
    b.mount(pane); await flush();
    find(pane, (x) => x.className.startsWith("brain-row"))[0].onclick(); await flush();
    const links = find(pane, (x) => x.className === "lnk");
    assert.deepStrictEqual(links.map((x) => x.textContent), ["Beta"]);
    assert.strictEqual(find(pane, (x) => x.className === "brain-body")[0].textContent, "see Beta and [[Nope]]");
    links[0].onclick(); await flush();
    assert(e.calls.ipc.some((c) => c[0] === "brain_note" && c[1].rel === "facts/beta.md"));
  });

  await test("Pin and Obsidian go over IPC with the scope and rel; nothing opens on its own", async () => {
    const e = env({}); const pane = new El("div"); const b = makeBrain(e.env);
    b.mount(pane); await flush();
    assert(e.calls.ipc.every((c) => c[0] === "brain_list"), "mounting only reads the list");
    find(pane, (x) => x.className.startsWith("brain-row"))[0].onclick(); await flush();
    find(pane, (x) => x.tag === "button" && x.textContent === "Unpin")[0].onclick(); await flush();
    find(pane, (x) => x.tag === "button" && x.textContent === "Open in Obsidian")[1].onclick(); await flush();
    const acts = e.calls.ipc.filter((c) => c[0] === "brain_pin" || c[0] === "brain_open");
    assert.deepStrictEqual(acts.map((c) => c[0]), ["brain_pin", "brain_open"]);
    assert.deepStrictEqual(acts[0][1], { scope: "ws", rel: "facts/alpha.md", pinned: false });
  });

  await test("each note shows its visibility as text; missing counts as orchestrator-only", async () => {
    const e = env({}); const pane = new El("div"); const b = makeBrain(e.env);
    b.mount(pane); await flush();
    assert.deepStrictEqual(find(pane, (x) => x.className === "brain-vis").map((x) => x.textContent), ["shared", "orchestrator-only"]);
    NOTES.push({ rel: "facts/c.md", title: "C", kind: "fact", tags: [], pinned: false, updated: "" });
    const e2 = env({}); const pane2 = new El("div"); makeBrain(e2.env).mount(pane2); await flush();
    NOTES.pop();
    assert.strictEqual(find(pane2, (x) => x.className === "brain-vis")[2].textContent, "orchestrator-only");
    find(pane, (x) => x.className.startsWith("brain-row"))[0].onclick(); await flush();
    assert(find(pane, (x) => x.className === "sub").some((x) => x.textContent.includes("shared")));
    assert(pane.all().every((x) => x.html === null));
  });

  await test("select(scope, rel) opens that note on the next mount (the Brief tab's Open in Brain tab)", async () => {
    const e = env({ "facts/beta.md": "BETA-BODY" }); const pane = new El("div"); const b = makeBrain(e.env);
    b.select("central", "facts/beta.md");
    b.mount(pane); await flush(); await flush();
    assert(e.calls.ipc[0][0] === "brain_list" && e.calls.ipc[0][1].scope === "central");
    assert(e.calls.ipc.some((c) => c[0] === "brain_note" && c[1].scope === "central" && c[1].rel === "facts/beta.md"));
    assert(find(pane, (x) => x.className === "brain-body")[0].textContent.includes("BETA-BODY"));
    // Only once: a later mount doesn't reopen it.
    const notes = e.calls.ipc.filter((c) => c[0] === "brain_note").length;
    b.mount(pane); await flush(); await flush();
    assert.strictEqual(e.calls.ipc.filter((c) => c[0] === "brain_note").length, notes);
  });

  await test("Compress lessons: the click calls lessons_compress for the shown Brain, then shows running; a refusal shows and reaches fail", async () => {
    let refuse = false; let running = []; const failed = []; const calls = [];
    const env2 = { doc, fail: (e) => failed.push(String(e)), running: () => running, workspace: () => "C:\\w",
      ipc: async (op, body) => {
        calls.push([op, body]);
        if (op === "brain_list") return { scope: body.scope, notes: NOTES, commit: false };
        if (op === "lessons_compress") { if (refuse) throw "Compress lessons is already running for this Brain"; running = ["ws:C:\\w"]; return { thread: "compress-ws", lessons: 2 }; }
        return { ok: true };
      } };
    const pane = new El("div"); makeBrain(env2).mount(pane); await flush();
    const btn = () => find(pane, (x) => x.tag === "button" && x.textContent.startsWith("Compress lessons"))[0];
    assert(btn() && !btn().disabled, "the button is there and enabled");
    btn().onclick(); await flush(); await flush();
    assert.deepStrictEqual(calls.filter((c) => c[0] === "lessons_compress"), [["lessons_compress", { scope: "ws" }]]);
    assert.strictEqual(btn().textContent, "Compress lessons: running");
    assert(btn().disabled, "no second click while it runs");
    compressRefresh();
    assert(btn().disabled, "still running: the state says so");
    find(pane, (x) => x.tag === "button" && x.textContent === "Central")[0].onclick(); await flush();
    assert(!btn().disabled, "the central Brain has no run");
    refuse = true;
    btn().onclick(); await flush(); await flush();
    assert.deepStrictEqual(calls.filter((c) => c[0] === "lessons_compress").map((c) => c[1].scope), ["ws", "central"]);
    assert.deepStrictEqual(failed, ["Compress lessons is already running for this Brain"], "the refusal reaches fail (a toast)");
    assert(find(pane, (x) => x.className === "sub brain-compress-err")[0].textContent.includes("already running"), "and shows by the button");
    assert(!btn().disabled, "a refused click can be tried again");
  });

  await test("Compress lessons: running clears when the app state says the run ended or failed", async () => {
    let running = ["ws:c:/w"];
    const env3 = { doc, fail: () => {}, running: () => running, workspace: () => "C:\\w",
      ipc: async (op, body) => (op === "brain_list" ? { scope: body.scope, notes: NOTES, commit: false } : { thread: "compress-ws" }) };
    const pane = new El("div"); makeBrain(env3).mount(pane); await flush();
    const btn = () => find(pane, (x) => x.tag === "button" && x.textContent.startsWith("Compress lessons"))[0];
    assert(btn().disabled && btn().textContent === "Compress lessons: running", "a run going (path case and slashes don't matter)");
    running = [];
    compressRefresh();
    assert(!btn().disabled && btn().textContent === "Compress lessons", "the run ended: free again");
    // A click that started a run stays "running" only until the next state.
    btn().onclick(); await flush(); await flush();
    assert(btn().disabled);
    compressRefresh();
    assert(!btn().disabled, "the state has no run (it failed at once): free again");
  });

  console.log(failures ? failures + " failed" : "all passed");
  process.exit(failures ? 1 : 0);
})();
