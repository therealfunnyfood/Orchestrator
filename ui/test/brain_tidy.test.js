"use strict";
// Headless test of the Brain tidy card (ui/brain_tidy.js) on a tiny fake document. Run:
//   node ui/test/brain_tidy.test.js
const assert = require("assert");
const { makeBrainTidy } = require("../brain_tidy.js");

let failures = 0;
const test = async (name, fn) => { try { await fn(); console.log("ok   " + name); } catch (e) { failures++; console.log("FAIL " + name + "\n     " + e.message); } };

class El {
  constructor(tag) { this.tag = tag; this.children = []; this._text = ""; this.className = ""; this.html = null; this.checked = false; this.disabled = false; }
  set textContent(t) { this._text = String(t); this.children = []; }
  get textContent() { return this._text + this.children.map((c) => c.textContent).join(""); }
  set innerHTML(t) { this.html = String(t); }
  append(...c) { this.children.push(...c); }
  all() { return [this, ...this.children.flatMap((c) => c.all())]; }
}
const doc = { createElement: (t) => new El(t) };
const flush = () => new Promise((r) => setImmediate(r));
const find = (root, pred) => root.all().filter(pred);
const btn = (root, label) => find(root, (x) => x.tag === "button" && x.textContent.startsWith(label))[0];

const EVIL = "<img src=x onerror=alert(1)>";
const V = {
  id: "n7", ws: "C:/w", kind: "brain_tidy",
  brain_tidy: { items: [{ hash: "h1", op: "edit", notes: ["facts/a.md"], titles: ["A"] }] },
};
const DIFF = {
  items: [
    { hash: "h1", op: "edit", notes: ["facts/a.md"], reason: "shorter " + EVIL, new_body: "new A " + EVIL, parts: [], old: [{ rel: "facts/a.md", title: "A", body: "old A " + EVIL }] },
    { hash: "h2", op: "merge", notes: ["facts/b.md", "facts/c.md"], reason: "same thing", new_body: "B and C", parts: [], old: [{ rel: "facts/b.md", title: "B", body: "b" }, { rel: "facts/c.md", title: "C", body: "c" }] },
    { hash: "h3", op: "split", notes: ["facts/d.md"], reason: "too long", new_body: "kept", parts: [{ title: "Second half", body: "rest" }], old: [{ rel: "facts/d.md", title: "D", body: "kept rest" }] },
  ],
};

function mk(opts = {}) {
  const calls = { ipc: [], dismiss: [], after: 0 };
  const env = {
    doc,
    ipc: async (op, body) => { calls.ipc.push([op, body]); if (op === "brain_tidy_diff") return DIFF; if (opts.fail) throw new Error("no"); return { ok: true }; },
    fail: (e) => { calls.failed = e.message; },
    dismiss: (v) => calls.dismiss.push(v.id),
    after: () => { calls.after++; },
  };
  return { calls, card: makeBrainTidy(env).card(V) };
}

(async () => {
  const settle = async () => { await flush(); await flush(); };
  await test("every item shows its before and after, nothing is ticked, Apply is off", async () => {
    const { card, calls } = mk(); await settle(); calls.ipc.shift();
    assert.strictEqual(find(card, (x) => x.className === "bt-item").length, 3);
    assert.strictEqual(find(card, (x) => x.className === "bt-before").length, 4);
    assert.strictEqual(find(card, (x) => x.className.startsWith("bt-after")).length, 4);
    assert(find(card, (x) => x.className === "bt-tick").every((c) => c.checked === false));
    assert.strictEqual(btn(card, "Apply ticked").textContent, "Apply ticked (0)");
    assert.strictEqual(btn(card, "Apply ticked").disabled, true);
    assert.strictEqual(calls.ipc.length, 0, "only the read-only diff was fetched");
  });

  await test("the diff is fetched over brain_tidy_diff by need id, and a pinned merge says so", async () => {
    const { card, calls } = mk(); await settle();
    assert.deepStrictEqual(calls.ipc[0], ["brain_tidy_diff", { id: "n7" }]);
    DIFF.items[1].keeps_pinned = true;
    const again = mk(); await settle();
    assert(find(again.card, (x) => x.className === "sub bt-pinned")[0].textContent.includes("stays pinned"));
    delete DIFF.items[1].keeps_pinned;
  });

  await test("Apply sends only the ticked hashes over brain_tidy_apply, then refreshes", async () => {
    const { card, calls } = mk(); await settle(); calls.ipc.shift();
    const ticks = find(card, (x) => x.className === "bt-tick");
    ticks[0].checked = true; ticks[0].onchange();
    ticks[2].checked = true; ticks[2].onchange();
    assert.strictEqual(btn(card, "Apply ticked").textContent, "Apply ticked (2)");
    await btn(card, "Apply ticked").onclick(); await flush();
    assert.deepStrictEqual(calls.ipc, [["brain_tidy_apply", { id: "n7", ticked: ["h1", "h3"] }]]);
    assert.strictEqual(calls.after, 1);
  });

  await test("unticking removes it; an empty tick set sends nothing", async () => {
    const { card, calls } = mk(); await settle(); calls.ipc.shift();
    const t = find(card, (x) => x.className === "bt-tick")[1];
    t.checked = true; t.onchange(); t.checked = false; t.onchange();
    await btn(card, "Apply ticked").onclick(); await flush();
    assert.strictEqual(calls.ipc.length, 0);
  });

  await test("Decline all dismisses the card and applies nothing", async () => {
    const { card, calls } = mk(); await settle(); calls.ipc.shift();
    btn(card, "Decline all").onclick();
    assert.deepStrictEqual(calls.dismiss, ["n7"]);
    assert.strictEqual(calls.ipc.length, 0);
  });

  await test("a failed apply is reported, not swallowed", async () => {
    const { card, calls } = mk({ fail: true }); await settle(); calls.ipc.shift();
    const t = find(card, (x) => x.className === "bt-tick")[0];
    t.checked = true; t.onchange();
    await btn(card, "Apply ticked").onclick(); await flush();
    assert.strictEqual(calls.failed, "no");
  });

  await test("note and reason text is only ever text, never HTML", async () => {
    const { card } = mk(); await settle();
    assert(card.all().every((x) => x.html === null));
    assert(card.textContent.includes(EVIL), "shown as plain text");
  });

  await test("the lessons card's Compress lessons calls lessons_compress for the card's Brain and workspace; running, then refusal shown", async () => {
    let refuse = false; let running = []; const calls = []; const failed = [];
    const env = { doc, fail: (e) => failed.push(String(e)), running: () => running, workspace: () => "C:/w1", ipc: async (op, body) => {
      calls.push([op, body]);
      if (op !== "lessons_compress") return { ok: true };
      if (refuse) throw "Compress lessons is already running for this Brain";
      running = ["ws:" + body.ws];
      return { thread: "compress-ws", lessons: 3 };
    } };
    const card = { id: "n9", kind: "heads_up", ws: "C:/w2", brain_tidy: { scope: "ws", lessons_over: true, items: [] } };
    let el = makeBrainTidy(env).compress(card);
    const b = () => find(el, (x) => x.tag === "button")[0];
    assert.strictEqual(b().textContent, "Compress lessons");
    // A run another click started (the state says so) shows as running on this card too.
    running = ["ws:C:/w4"];
    const other = makeBrainTidy(env).compress({ ...card, ws: "C:/w4" });
    assert(find(other, (x) => x.tag === "button")[0].disabled, "a run in the app state shows as running");
    running = [];
    b().onclick(); await settle();
    assert.deepStrictEqual(calls, [["lessons_compress", { scope: "ws", ws: "C:/w2" }]], "the card's own Brain, never another op");
    assert.strictEqual(b().textContent, "Compress lessons: running");
    assert(b().disabled);
    // A redraw of Needs you (a new card) keeps the running state: the app state says so.
    el = makeBrainTidy(env).compress(card);
    assert(b().disabled, "still running after a redraw");
    running = [];
    require("../brain.js").compressRefresh();
    assert(!b().disabled, "the run ended: the card's button is free again");
    // Another workspace's card: refused by the app, shown by the button and sent to fail.
    refuse = true;
    el = makeBrainTidy(env).compress({ ...card, ws: "C:/w3" });
    b().onclick(); await settle();
    assert.deepStrictEqual(failed, ["Compress lessons is already running for this Brain"]);
    assert(find(el, (x) => x.className === "sub brain-compress-err")[0].textContent.includes("already running"));
    assert(!b().disabled);
    assert(el.all().every((x) => x.html === null));
  });

  console.log(failures ? failures + " failed" : "all passed");
  process.exit(failures ? 1 : 0);
})();
