import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { chromium, webkit } from "playwright";
import { box, countPixels, glb, openScene, says } from "./glb.mjs";

const engine = process.env.DIAGRAM_ENGINE === "webkit" ? webkit : chromium;
let browser;
before(async () => { browser = await engine.launch({ executablePath: process.env.DIAGRAM_BROWSER }); });
after(async () => { await browser?.close(); });

const cube = glb({ nodes: [{ name: "cube", positions: box([0, 0, 0], [1, 1, 1]) }] });

const scene = (t, spec, files) => openScene(browser, t, spec, files);

/// Looks straight along -z at a flat scene on black, 8 units high.
const front = { background: "#000000", grid: false, camera: { position: [0, 0, 10], target: [0, 0, 0], fov: 43.6 } };
const lit = (r, g, b) => r + g + b > 60;

/// A horizontal line 6 units long at height `y`.
const line = (y, color) => ({ mode: "lines", positions: [[-3, y, 0], [3, y, 0]], color });
const layered = (layers, extra = {}) => ({ ...front, objects: [{ type: "model", file: "f1", fit: 6, layers, ...extra }] });

test("a layer takes its color, and one without a style keeps the file color", async t => {
  const file = glb({ nodes: [{ name: "optic lobe.L", ...line(1, [0, 0, 1]) }, { name: "rest", ...line(-1, [0, 1, 0]) }] });
  const page = await scene(t, layered({ "optic lobe.L": { color: "#ff0000", thickness: 6 } }), { f1: file });
  assert.ok((await countPixels(page, (r, g, b) => r > 120 && g < 90 && b < 90)).count > 500, "the styled layer is red");
  assert.ok((await countPixels(page, (r, g, b) => g > 120 && r < 90 && b < 90)).count > 100, "the other stays green");
  assert.equal((await countPixels(page, (r, g, b) => b > 120 && r < 90)).count, 0);
});

test("a thicker line layer covers more pixels", async t => {
  const file = glb({ nodes: [{ name: "a", ...line(0) }] });
  const thin = await countPixels(await scene(t, layered({ a: { thickness: 1 } }), { f1: file }), lit);
  const thick = await countPixels(await scene(t, layered({ a: { thickness: 8 } }), { f1: file }), lit);
  assert.ok(thin.count > 100 && thick.count > thin.count * 3, `${thin.count} then ${thick.count}`);
});

test("points draw round, at the size asked", async t => {
  const file = glb({ nodes: [{ name: "cells", mode: "points", positions: [[-3, 0, 0], [3, 0, 0]] }] });
  const page = await scene(t, layered({ cells: { size: 20 } }), { f1: file });
  const left = await countPixels(page, (r, g, b, x) => lit(r, g, b) && x < page.viewportSize().width / 2);
  const width = left.right - left.left + 1;
  assert.ok(Math.abs(width - 20) <= 2, `${width} px wide`);
  assert.ok(Math.abs(left.count / width ** 2 - Math.PI / 4) < 0.08, `fills ${left.count / width ** 2} of its square`);
});

test("glow brightens pixels beside a line", async t => {
  const file = glb({ nodes: [{ name: "a", ...line(0, [1, 0.4, 0.2]) }] });
  const tint = (r, g, b) => r + g + b > 12;
  const plain = await countPixels(await scene(t, layered({ a: { thickness: 4 } }), { f1: file }), tint);
  const glowing = await countPixels(await scene(t, layered({ a: { thickness: 4, glow: 1 } }), { f1: file }), tint);
  assert.ok(glowing.bottom - glowing.top > plain.bottom - plain.top + 6);
});

test("a hidden layer draws nothing and does not affect framing", async t => {
  const far = { name: "far", positions: box([400, 0, 0], [401, 1, 1]) }, near = { name: "near", positions: box([0, 0, 0], [20, 20, 20]) };
  const spec = layers => ({ background: "#000000", grid: false, objects: [{ type: "model", file: "f1", layers }] });
  const both = await countPixels(await scene(t, spec({}), { f1: glb({ nodes: [near, far] }) }), lit);
  const page = await scene(t, spec({ far: { visible: false } }), { f1: glb({ nodes: [near, far] }) });
  assert.ok((await countPixels(page, lit)).count > both.count * 5, "the visible layer fills the view");
  assert.match(await says(page, "meta"), /^1 object · 12 triangles$/);
});

test("a layer label names the layer, and glow lights a mesh", async t => {
  const page = await scene(t, layered({ cube: { label: "Neurons", color: "#ff0000", glow: 1 } }), { f1: cube });
  assert.deepEqual(await page.locator("#labels .label").allTextContents(), ["Neurons"]);
  assert.ok((await countPixels(page, r => r > 200)).count > 1000);
});

test("a see-through surface shows the layers inside it", async t => {
  const file = glb({ nodes: [
    { name: "shell", positions: box([-3, -2, -1], [3, 2, 1]), color: [0, 0, 1] },
    { name: "fibers", ...line(0, [0, 1, 0]), positions: [[-2, 0, 0], [2, 0, 0]] },
  ] });
  const page = await scene(t, layered({ shell: { opacity: 0.1 }, fibers: { thickness: 6, opacity: 0.6, glow: 0.5 } }), { f1: file });
  assert.ok((await countPixels(page, (r, g, b) => g > 100 && b < 120)).count > 300);
});

test("a layer under another keeps the outer style it does not change", async t => {
  const file = glb({ nodes: [{ name: "outer", ...line(1, [0, 1, 0]), children: [1] }, { name: "inner", ...line(-1, [0, 1, 0]) }] });
  const style = { color: "#ff0000", thickness: 6 };
  const green = (r, g, b) => g > 120 && r < 90, red = (r, g, b) => r > 120 && g < 90;
  const named = await scene(t, layered({ outer: style, inner: { label: "Inner" } }), { f1: file });
  assert.equal((await countPixels(named, green)).count, 0);
  assert.equal(await named.locator("#labels .label").count(), 1);
  const both = (await countPixels(named, red)).count;

  const hidden = await scene(t, layered({ outer: { ...style, visible: false }, inner: { visible: true } }), { f1: file });
  const inner = (await countPixels(hidden, red)).count;
  assert.ok(inner > 500 && inner < both, `${inner} of ${both}`);
});

test("a clip on a hidden layer still moves what is under it", async t => {
  const file = glb({ nodes: [{ name: "outer", positions: box([0, 0, 0], [1, 1, 1]), children: [1] }, { name: "inner", positions: box([2, 0, 0], [3, 1, 1]) }], clip: { name: "Lift", node: "outer", to: [0, 3, 0] } });
  const page = await scene(t, layered({ outer: { visible: false }, inner: { visible: true, label: "Inner" } }, { fit: 2, position: [0, -2, 0], clip: "Lift" }), { f1: file });
  const seen = new Set();
  for (let i = 0; i < 8; i++) {
    seen.add(await page.locator("#labels .label").evaluate(el => parseFloat(el.style.top)));
    await page.waitForTimeout(120);
  }
  assert.ok(Math.max(...seen) - Math.min(...seen) > 40);
});

test("a rigged model stays in view while something moves", async t => {
  const file = glb({ nodes: [{ name: "body", positions: box([0, 0, 0], [1000, 1000, 1000]) }], skinned: true });
  const page = await scene(t, { background: "#000000", grid: false, objects: [
    { type: "model", file: "f1", fit: 4 }, { type: "box", size: 0.2, keys: [{ t: 0, position: [3, 0, 0] }, { t: 1, position: [3, 1, 0] }] },
  ] }, { f1: file });
  const seen = await countPixels(page, lit);
  assert.ok(seen.right - seen.left > seen.height / 4, `${seen.right - seen.left} px wide`);
});

test("a named clip plays, and only on the copy that asks for it", async t => {
  const file = glb({ nodes: [{ name: "part", positions: box([0, 0, 0], [1, 1, 1]) }], clip: { name: "Lift", node: "part", to: [0, 3, 0] } });
  const page = await scene(t, { ...front, objects: [
    { type: "model", file: "f1", fit: 1, position: [-3, -2, 0], clip: "Lift", layers: { part: { label: "Moving" } } },
    { type: "model", file: "f1", fit: 1, position: [3, -2, 0], layers: { part: { label: "Still" } } },
  ] }, { f1: file });
  const height = text => page.locator("#labels .label", { hasText: text }).evaluate(el => parseFloat(el.style.top));
  const moving = new Set(), still = new Set();
  for (let i = 0; i < 8; i++) {
    moving.add(await height("Moving")); still.add(await height("Still"));
    await page.waitForTimeout(120);
  }
  assert.ok(Math.max(...moving) - Math.min(...moving) > 40, `moved ${[...moving]}`);
  assert.equal(still.size, 1);
});

test("fading a model with keys fades all its layers", async t => {
  const file = glb({ nodes: [{ name: "a", ...line(1) }, { name: "b", mode: "points", positions: [[0, -1, 0]] }, { name: "c", positions: box([-1, -1, 0], [1, 0, 1]) }] });
  const page = await scene(t, { ...layered({ a: { thickness: 5, glow: 1 }, b: { size: 20 } }, { keys: [{ t: 0, opacity: 1 }, { t: 0.2, opacity: 0 }] }), loop: false }, { f1: file });
  await page.locator("#play").getByText("Play", { exact: true }).waitFor();
  assert.equal((await countPixels(page, lit)).count, 0);
});

test("300,000 line segments draw", { timeout: 60000 }, async t => {
  const positions = new Float32Array(300000 * 6);
  for (let i = 0; i < positions.length; i++) positions[i] = Math.sin(i * 12.9898) * 50;
  const page = await scene(t, layered({ web: { thickness: 1.5, opacity: 0.4 } }), { f1: glb({ nodes: [{ name: "web", mode: "lines", positions }] }) });
  assert.equal(await says(page, "status"), "");
  assert.equal(await says(page, "meta"), "1 object · 300,000 lines");
});

test("a moving scene stops drawing while scrolled away", async t => {
  const page = await scene(t, { objects: [{ type: "box", spin: [0, 90, 0] }] });
  const frames = () => page.evaluate(async () => {
    const real = window.requestAnimationFrame;
    let count = 0;
    window.requestAnimationFrame = run => { count++; return real(run); };
    await new Promise(done => setTimeout(done, 500));
    window.requestAnimationFrame = real;
    return count;
  });
  assert.ok(await frames() > 3);
  await page.evaluate(() => { document.body.style.paddingTop = "3000px"; });
  await page.waitForTimeout(300);
  assert.ok(await frames() <= 1);
  await page.evaluate(() => { document.body.style.paddingTop = ""; });
  await page.waitForTimeout(300);
  assert.ok(await frames() > 3);
});
