import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { chromium, webkit } from "playwright";
import { box, countPixels, giveFile, glb, openScene, says } from "./glb.mjs";

const engine = process.env.DIAGRAM_ENGINE === "webkit" ? webkit : chromium;
let browser;
before(async () => { browser = await engine.launch({ executablePath: process.env.DIAGRAM_BROWSER }); });
after(async () => { await browser?.close(); });

const cube = glb({ nodes: [{ name: "cube", positions: box([0, 0, 0], [1, 1, 1]) }] });

const scene = (t, spec, files) => openScene(browser, t, spec, files);
const actions = page => page.evaluate(() => window.messages.map(m => m.action));

/// Looks straight along -z at a flat scene on black, 8 units high.
const front = { background: "#000000", grid: false, camera: { position: [0, 0, 10], target: [0, 0, 0], fov: 43.6 } };
const lit = (r, g, b) => r + g + b > 60;

test("a scene shows its shapes first, then the model it is given", async t => {
  const page = await scene(t, { objects: [{ type: "box" }, { type: "model", file: "f1" }] });
  assert.ok((await actions(page)).includes("rendered"));
  assert.equal(await says(page, "status"), "Loading model...");
  assert.match(await says(page, "meta"), /^1 object /);

  await giveFile(page, "f1", cube);
  await page.waitForFunction(() => document.getElementById("status").textContent === "");
  assert.match(await says(page, "meta"), /^2 objects · 24 triangles$/);
});

test("a block with only a model waits for it instead of failing", async t => {
  const page = await scene(t, { objects: [{ type: "group", children: [{ type: "model", file: "f1" }] }] });
  assert.equal((await actions(page)).includes("error"), false);
  assert.equal(await page.locator("#code").isVisible(), false);
  await giveFile(page, "f1", cube);
  await page.waitForFunction(() => document.getElementById("meta").textContent.startsWith("1 object "));
});

test("fit centers the model and scales its longest side", async t => {
  const long = glb({ nodes: [{ name: "bar", positions: box([1000, 50, -5], [1200, 60, 5]) }] });
  const page = await scene(t, { ...front, objects: [{ type: "model", file: "f1", fit: 4 }] }, { f1: long });
  const seen = await countPixels(page, lit);
  const unit = seen.height / 8;
  assert.ok(Math.abs((seen.right - seen.left) / unit - 4) < 0.15, `${(seen.right - seen.left) / unit} units wide`);
  assert.ok(Math.abs((seen.left + seen.right) / 2 - seen.width / 2) < 4 && Math.abs((seen.top + seen.bottom) / 2 - seen.height / 2) < 4);
});

test("one missing file leaves the rest drawn", async t => {
  const page = await scene(t, { objects: [{ type: "model", file: "gone" }, { type: "model", file: "f2" }] });
  await page.evaluate(() => window.sceneFile({ id: "gone", error: "This file is no longer kept." }));
  await giveFile(page, "f2", cube);
  await page.waitForFunction(() => document.getElementById("status").textContent !== "Loading model...");
  assert.equal(await says(page, "status"), "This file is no longer kept.");
  assert.match(await says(page, "meta"), /^1 object /);
});

test("a file that is not a GLB, or is compressed, says why", async t => {
  const spec = { objects: [{ type: "box" }, { type: "model", file: "f1" }] };
  const page = await scene(t, spec);
  const compressed = extension => glb({ nodes: [{ name: "a", positions: box([0, 0, 0], [1, 1, 1]) }], extensionsRequired: [extension] });

  for (const [bytes, reason] of [
    [Buffer.from("not a model at all"), "Could not read this model."],
    [Buffer.alloc(0), "Could not read this model."],
    [cube.subarray(0, 200), "Could not read this model."],
    [compressed("KHR_draco_mesh_compression"), "This model is compressed in a way the app cannot read."],
    [compressed("EXT_meshopt_compression"), "This model is compressed in a way the app cannot read."],
  ]) {
    await giveFile(page, "f1", bytes);
    assert.equal(await says(page, "status"), reason);
    assert.match(await says(page, "meta"), /^1 object /);
  }
});

test("a file for an id the block does not name is ignored", async t => {
  const page = await scene(t, { objects: [{ type: "box" }] });
  await giveFile(page, "other", cube);
  assert.match(await says(page, "meta"), /^1 object /);
  assert.deepEqual((await actions(page)).filter(action => action === "rendered"), ["rendered"]);
});

test("a repeat render, as on a skin change, keeps the models", async t => {
  const spec = { objects: [{ type: "model", file: "f1" }] };
  const page = await scene(t, spec, { f1: cube });
  await page.evaluate(source => window.renderScene3D({ source, dark: false }), JSON.stringify(spec));
  assert.equal(await says(page, "status"), "");
  assert.match(await says(page, "meta"), /^1 object /);
});

test("a file that comes while the engine still loads is not lost", async t => {
  const page = await browser.newPage();
  t.after(() => page.close());
  await page.goto(new URL("../assets/scene3d.html", import.meta.url).href);
  await page.evaluate(({ source, base64 }) => {
    void window.renderScene3D({ source });
    void window.renderScene3D({ source, dark: false });
    void window.sceneFile({ id: "f1", bytes: Uint8Array.from(atob(base64), char => char.charCodeAt(0)).buffer });
  }, { source: JSON.stringify({ objects: [{ type: "model", file: "f1" }] }), base64: cube.toString("base64") });
  await page.waitForFunction(() => document.getElementById("meta").textContent.startsWith("1 object ") && !document.getElementById("status").textContent);
});
