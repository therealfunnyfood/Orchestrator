"use strict";
// Headless test of the image viewer's zoom/pan maths (ui/app.js "image viewer"). Run:
//   node ui/test/imgview.test.js
// Loads only the pure block (up to "end of the maths") into a VM; no DOM, no window.

const fs = require("fs");
const path = require("path");
const vm = require("vm");
const assert = require("assert");

const app = fs.readFileSync(path.join(__dirname, "..", "app.js"), "utf8").replace(/\r\n/g, "\n");
const a = app.indexOf("// ---------------------------------------------------------------- image viewer");
const b = app.indexOf("// ---- end of the maths");
assert(a > 0 && b > a, "the image viewer maths block wasn't found in app.js");
const m = vm.runInNewContext(app.slice(a, b) + "\n({ ivFit, ivClamp, ivZoomAt, ivAtScale, ivPinch, ivWheelPan, IV_MIN, IV_MAX })", {});
const near = (x, y, msg) => assert(Math.abs(x - y) < 1e-6, `${msg || ""} ${x} != ${y}`);

let failures = 0;
const test = (name, fn) => { try { fn(); console.log("ok   " + name); } catch (e) { failures++; console.log("FAIL " + name + "\n     " + e.message); } };

const VW = 1000, VH = 600;

test("fit: shrinks to the window, never enlarges", () => {
  near(m.ivFit(VW, VH, 2000, 600), 0.5);
  near(m.ivFit(VW, VH, 500, 1200), 0.5);
  near(m.ivFit(VW, VH, 100, 100), 1);
});

test("fitted image is centred", () => {
  const v = m.ivAtScale(m.ivFit(VW, VH, 2000, 600), VW, VH, 2000, 600);
  near(v.s, 0.5); near(v.x, 0); near(v.y, 150);
  const t = m.ivAtScale(m.ivFit(VW, VH, 100, 3000), VW, VH, 100, 3000);
  near(t.s, 0.2); near(t.y, 0); near(t.x, 490);
});

test("100%: image at natural size, centred when smaller, edge-aligned when larger", () => {
  const small = m.ivAtScale(1, VW, VH, 400, 300);
  near(small.x, 300); near(small.y, 150);
  const big = m.ivZoomAt(m.ivAtScale(0.5, VW, VH, 2000, 1200), 1, VW / 2, VH / 2, VW, VH, 2000, 1200);
  near(big.s, 1); near(big.x, -500); near(big.y, -300);
});

test("zoom keeps the point under the cursor fixed", () => {
  const iw = 4000, ih = 3000;
  let v = m.ivAtScale(1, VW, VH, iw, ih);
  v = { s: 1, x: -1200, y: -900 };
  const px = 300, py = 200;
  const ix = (px - v.x) / v.s, iy = (py - v.y) / v.s; // image point under the cursor
  const z = m.ivZoomAt(v, 2, px, py, VW, VH, iw, ih);
  near((px - z.x) / z.s, ix, "x"); near((py - z.y) / z.s, iy, "y");
  near(z.s, 2);
});

test("pan is clamped so every edge of a big image is reachable and no gap shows", () => {
  const iw = 800, ih = 8000, s = 1; // very tall
  const hi = m.ivClamp({ s, x: 999, y: 999 }, VW, VH, iw, ih);
  near(hi.y, 0); near(hi.x, (VW - iw) / 2); // top edge flush, small width centred
  const lo = m.ivClamp({ s, x: -999, y: -99999 }, VW, VH, iw, ih);
  near(lo.y, VH - ih, "bottom edge reachable");
  const wide = m.ivClamp({ s, x: 5, y: 5 }, VW, VH, 9000, 300);
  near(wide.x, 0); near(wide.y, (VH - 300) / 2);
  const wl = m.ivClamp({ s, x: -1e6, y: 0 }, VW, VH, 9000, 300);
  near(wl.x, VW - 9000);
});

test("zoom limits: 5% .. 1600%, and the lower limit can be relaxed for very long images", () => {
  let v = m.ivAtScale(1, VW, VH, 2000, 1000);
  near(m.ivZoomAt(v, 100, 0, 0, VW, VH, 2000, 1000).s, 16);
  near(m.ivZoomAt(v, 0.001, 0, 0, VW, VH, 2000, 1000).s, 0.05);
  const lo = m.ivFit(VW, VH, 100, 30000); // 0.02
  near(m.ivZoomAt(v, 0.001, 0, 0, VW, VH, 100, 30000, Math.min(m.IV_MIN, lo)).s, 0.02);
});

test("zooming out of a zoomed view re-centres once the image fits", () => {
  const v = m.ivZoomAt({ s: 2, x: -700, y: -400 }, 0.25, 100, 100, VW, VH, 1000, 500);
  near(v.x, 375); near(v.y, 237.5);
});

test("pinch: the image point under the start midpoint follows the midpoint, scale follows the spread", () => {
  const iw = 4000, ih = 3000, v0 = { s: 1, x: -1200, y: -900 };
  const c0 = [300, 200], c1 = [420, 260];
  const ix = (c0[0] - v0.x) / v0.s, iy = (c0[1] - v0.y) / v0.s;
  const v = m.ivPinch(v0, c0, 100, c1, 200, VW, VH, iw, ih);
  near(v.s, 2);
  near((c1[0] - v.x) / v.s, ix, "x"); near((c1[1] - v.y) / v.s, iy, "y");
  near(m.ivPinch(v0, c0, 100, c0, 1e6, VW, VH, iw, ih).s, 16, "max");
  near(m.ivPinch(v0, c0, 100, c0, 0.001, VW, VH, iw, ih).s, 0.05, "min");
  near(m.ivPinch(v0, c0, 0, c0, 50, VW, VH, iw, ih).s, 16, "zero start distance doesn't blow up");
});

test("wheel pan: content moves against the delta and stays clamped", () => {
  const v = m.ivWheelPan({ s: 1, x: -100, y: -100 }, 30, -20, VW, VH, 4000, 3000);
  near(v.x, -130); near(v.y, -80);
  const end = m.ivWheelPan({ s: 1, x: -100, y: -100 }, 1e6, 1e6, VW, VH, 4000, 3000);
  near(end.x, VW - 4000); near(end.y, VH - 3000);
  const top = m.ivWheelPan({ s: 1, x: -100, y: -100 }, -1e6, -1e6, VW, VH, 4000, 3000);
  near(top.x, 0); near(top.y, 0);
  const fit = m.ivWheelPan({ s: 0.5, x: 0, y: 150 }, 50, 50, VW, VH, 2000, 600); // fits: stays centred
  near(fit.x, 0); near(fit.y, 150);
});

test("the review screen's key handler yields while the viewer is open", () => {
  const src = fs.readFileSync(path.join(__dirname, "..", "pipe_review.js"), "utf8").replace(/\r\n/g, "\n");
  const i = src.indexOf("function pipeReviewKey(");
  assert(i >= 0, "pipeReviewKey not found");
  const body = src.slice(i, src.indexOf("\n}\n", i) + 3);
  const calls = [];
  const ctx = { PR: { box: {} }, viewerOpen: true };
  for (const f of ["pipeReviewClose", "pipeReviewGo", "pipeReviewApprove", "pipeReviewRedo", "pipeReviewPick"]) ctx[f] = () => calls.push(f);
  ctx.ivOpen = () => ctx.viewerOpen;
  vm.runInNewContext(body + "\nthis.key = pipeReviewKey;", ctx);
  const press = (key) => ctx.key({ key, target: null, preventDefault() {}, stopPropagation() {} });
  for (const k of ["Escape", "ArrowRight", "ArrowLeft", "a", "r", "1"]) press(k);
  assert.deepStrictEqual(calls, [], "no review action while the viewer is open");
  ctx.viewerOpen = false;
  press("Escape");
  assert(calls.includes("pipeReviewClose"), "the handler is live once the viewer is closed (guards the test itself)");
});

console.log(failures ? `${failures} failed` : "all passed");
process.exit(failures ? 1 : 0);
