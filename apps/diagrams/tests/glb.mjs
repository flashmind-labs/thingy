// Small GLB files for tests, and what a drawn scene looks like.

import { after, before } from "node:test";

const MODES = { points: 0, lines: 1, triangles: 4 };

/// A GLB of named nodes, each one drawable. `positions` is a list of points or a flat
/// Float32Array, and `children` are places in `nodes`. `clip` moves `node` from its place to
/// `to` in one second. `skinned` stores the first node's points 1000 times larger, which its
/// bone undoes.
export function glb({ nodes, extensionsRequired, clip, skinned = false }) {
  const parts = [], bufferViews = [], accessors = [];
  let length = 0;
  const add = (floats, type, count, bounds = {}) => {
    parts.push(Buffer.from(floats.buffer, floats.byteOffset, floats.byteLength));
    bufferViews.push({ buffer: 0, byteOffset: length, byteLength: floats.byteLength });
    length += floats.byteLength;
    return accessors.push({ bufferView: bufferViews.length - 1, componentType: floats instanceof Uint16Array ? 5123 : 5126, type, count, ...bounds }) - 1;
  };

  const json = {
    asset: { version: "2.0" },
    scene: 0,
    scenes: [{ nodes: nodes.map((_, at) => at).filter(at => !nodes.some(({ children }) => children?.includes(at))) }],
    nodes: nodes.map(({ name, children }, mesh) => ({ name, mesh, ...(children ? { children } : {}) })),
    meshes: [], materials: [], bufferViews, accessors,
  };

  for (const { mode = "triangles", positions, color = [1, 1, 1] } of nodes) {
    const flat = positions instanceof Float32Array ? positions : Float32Array.from(positions.flat());
    const min = [Infinity, Infinity, Infinity], max = [-Infinity, -Infinity, -Infinity];
    flat.forEach((v, i) => { min[i % 3] = Math.min(min[i % 3], v); max[i % 3] = Math.max(max[i % 3], v); });
    const POSITION = add(flat, "VEC3", flat.length / 3, { min, max });
    const material = json.materials.push({ pbrMetallicRoughness: { baseColorFactor: [...color, 1], metallicFactor: 0 }, doubleSided: true }) - 1;
    json.meshes.push({ primitives: [{ attributes: { POSITION }, mode: MODES[mode], material }] });
  }

  if (skinned) {
    const { attributes } = json.meshes[0].primitives[0], { count } = accessors[attributes.POSITION];
    attributes.JOINTS_0 = add(new Uint16Array(count * 4), "VEC4", count);
    attributes.WEIGHTS_0 = add(Float32Array.from({ length: count * 4 }, (_, at) => at % 4 ? 0 : 1), "VEC4", count);
    const small = Float32Array.of(0.001, 0, 0, 0, 0, 0.001, 0, 0, 0, 0, 0.001, 0, 0, 0, 0, 1);
    const joint = json.nodes.push({ name: "bone" }) - 1;
    json.skins = [{ joints: [joint], inverseBindMatrices: add(small, "MAT4", 1) }];
    json.nodes[0].skin = 0;
    json.scenes[0].nodes.push(joint);
  }

  if (clip) {
    const input = add(Float32Array.of(0, 1), "SCALAR", 2, { min: [0], max: [1] });
    const output = add(Float32Array.of(0, 0, 0, ...clip.to), "VEC3", 2);
    const node = nodes.findIndex(({ name }) => name === clip.node);
    json.animations = [{ name: clip.name, samplers: [{ input, output }], channels: [{ sampler: 0, target: { node, path: "translation" } }] }];
  }

  if (extensionsRequired) Object.assign(json, { extensionsRequired, extensionsUsed: extensionsRequired });
  json.buffers = [{ byteLength: length }];

  let text = Buffer.from(JSON.stringify(json));
  text = Buffer.concat([text, Buffer.alloc((4 - text.length % 4) % 4, " ")]);
  const u32 = (...values) => Buffer.from(Uint32Array.from(values).buffer);
  return Buffer.concat([
    Buffer.from("glTF"), u32(2, 28 + text.length + length),
    u32(text.length), Buffer.from("JSON"), text,
    u32(length), Buffer.from("BIN\0"), ...parts,
  ]);
}

/// A box of 12 triangles between two corners.
export function box([x0, y0, z0], [x1, y1, z1]) {
  const at = i => [i & 1 ? x1 : x0, i & 2 ? y1 : y0, i & 4 ? z1 : z0];
  return [0, 2, 1, 1, 2, 3, 4, 5, 6, 5, 7, 6, 0, 1, 4, 1, 5, 4, 2, 6, 3, 3, 6, 7, 0, 4, 2, 2, 4, 6, 1, 3, 5, 3, 7, 5].map(at);
}

/// Gives a page's scene a file, as its host does.
export const giveFile = (page, id, bytes) => page.evaluate(({ id, base64 }) =>
  window.sceneFile({ id, bytes: Uint8Array.from(atob(base64), char => char.charCodeAt(0)).buffer }), { id, base64: bytes.toString("base64") });

/// The browser a file's tests share. Call it at the top of the file, and what it returns in a test.
/// Takes Playwright's engines, since the desktop's specs use this file with their own Playwright.
export function sharedBrowser({ chromium, webkit }) {
  const engine = process.env.DIAGRAM_ENGINE === "webkit" ? webkit : chromium;
  let browser;
  before(async () => { browser = await engine.launch({ executablePath: process.env.DIAGRAM_BROWSER }); });
  after(async () => { await browser?.close(); });
  return () => browser;
}

/// A page of `asset` that keeps what it tells its host in `window.messages`.
export async function hostedPage(browser, t, asset, options = {}) {
  const page = await browser.newPage(options);
  t.after(() => page.close());
  await page.addInitScript(() => { window.messages = []; window.thingyDiagram = { postMessage: text => window.messages.push(JSON.parse(text)) }; });
  await page.goto(new URL(`../assets/${asset}`, import.meta.url).href);
  return page;
}

/// A file of one cube.
export const cube = glb({ nodes: [{ name: "cube", positions: box([0, 0, 0], [1, 1, 1]) }] });

/// Looks straight along -z at a flat scene on black, 8 units high.
export const front = { background: "#000000", grid: false, camera: { position: [0, 0, 10], target: [0, 0, 0], fov: 43.6 } };
export const lit = (r, g, b) => r + g + b > 60;

/// A page that drew `spec` and was then given `files`, by id. It is small, since tests draw
/// without a graphics card.
export async function openScene(browser, t, spec, files = {}) {
  const page = await hostedPage(browser, t, "scene3d.html", { viewport: { width: 480, height: 400 } });
  await page.evaluate(source => window.renderScene3D({ source, expanded: true }), JSON.stringify(spec));
  for (const [id, bytes] of Object.entries(files)) await giveFile(page, id, bytes);
  if (Object.keys(files).length) await page.waitForFunction(() => document.getElementById("status").textContent !== "Loading model...");
  return page;
}

/// The text of a part of the scene's page.
export const says = (page, id) => page.locator(`#${id}`).textContent();

/// How many pixels of a scene's saved picture pass `test(r, g, b, x, y)`, and where they are.
export async function countPixels(page, test) {
  await page.evaluate(() => { window.messages = window.messages.filter(m => m.action !== "save"); });
  await page.locator("#export").click();
  await page.locator("#png").click();
  const { width, height, pixels } = await page.evaluate(async () => {
    const image = new Image();
    image.src = `data:image/png;base64,${window.messages.find(m => m.action === "save").data}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.width; canvas.height = image.height;
    const context = canvas.getContext("2d");
    context.drawImage(image, 0, 0);
    const { data } = context.getImageData(0, 0, image.width, image.height);
    let text = "";
    for (let i = 0; i < data.length; i += 8192) text += String.fromCharCode(...data.subarray(i, i + 8192));
    return { width: image.width, height: image.height, pixels: btoa(text) };
  });
  const data = Buffer.from(pixels, "base64");
  const seen = { count: 0, left: Infinity, right: -1, top: Infinity, bottom: -1, width, height };

  for (let i = 0; i < data.length; i += 4) {
    const x = i / 4 % width, y = Math.floor(i / 4 / width);
    if (!test(data[i], data[i + 1], data[i + 2], x, y)) continue;
    seen.count++;
    seen.left = Math.min(seen.left, x); seen.right = Math.max(seen.right, x);
    seen.top = Math.min(seen.top, y); seen.bottom = Math.max(seen.bottom, y);
  }
  return seen;
}
