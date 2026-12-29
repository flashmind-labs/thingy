import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import { utils, write } from "xlsx";
import { openDesktop, pageErrors, PHONES } from "./harness.ts";

const csp: string = JSON.parse(readFileSync(new URL("../../src-tauri/tauri.conf.json", import.meta.url), "utf8")).app.security.csp;
const base64 = (value: string | Uint8Array) => Buffer.from(value).toString("base64");

function workbook(): string {
  const book = utils.book_new();
  utils.book_append_sheet(book, utils.aoa_to_sheet([["Item", "Cost"], ...Array.from({ length: 999 }, (_, at) => [`Item ${at + 1} with a long name that does not fit its column at all, not even close`, at + 1])]), "Costs");
  utils.book_append_sheet(book, utils.aoa_to_sheet([["Second sheet"]]), "Notes");
  return base64(new Uint8Array(write(book, { type: "array", bookType: "xlsx" }) as ArrayBuffer));
}

/// One second of a tone.
function wav(): string {
  const rate = 8000, out = Buffer.alloc(44 + rate);
  out.write("RIFF", 0); out.writeUInt32LE(36 + rate, 4); out.write("WAVEfmt ", 8); out.writeUInt32LE(16, 16); out.writeUInt16LE(1, 20); out.writeUInt16LE(1, 22);
  out.writeUInt32LE(rate, 24); out.writeUInt32LE(rate, 28); out.writeUInt16LE(1, 32); out.writeUInt16LE(8, 34); out.write("data", 36); out.writeUInt32LE(rate, 40);
  for (let at = 0; at < rate; at++) out[44 + at] = 128 + Math.round(20 * Math.sin(at / 3));
  return out.toString("base64");
}

/// A triangle that slides for two seconds, with its data in the file.
function gltf(): string {
  const floats = new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0, /* times */ 0, 2, /* places */ 0, 0, 0, 1, 0, 0]);
  return base64(JSON.stringify({
    asset: { version: "2.0" }, scene: 0, scenes: [{ nodes: [0] }], nodes: [{ mesh: 0 }], meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }],
    buffers: [{ byteLength: floats.byteLength, uri: `data:application/octet-stream;base64,${base64(new Uint8Array(floats.buffer))}` }],
    bufferViews: [{ buffer: 0, byteOffset: 0, byteLength: 36 }, { buffer: 0, byteOffset: 36, byteLength: 8 }, { buffer: 0, byteOffset: 44, byteLength: 24 }],
    accessors: [{ bufferView: 0, componentType: 5126, count: 3, type: "VEC3", min: [0, 0, 0], max: [1, 1, 0] }, { bufferView: 1, componentType: 5126, count: 2, type: "SCALAR", min: [0], max: [2] }, { bufferView: 2, componentType: 5126, count: 2, type: "VEC3" }],
    animations: [{ name: "Slide", samplers: [{ input: 1, output: 2 }], channels: [{ sampler: 0, target: { node: 0, path: "translation" } }] }],
  }));
}

/// A second of green, 64 by 36.
const VIDEO = "GkXfo59ChoEBQveBAULygQRC84EIQoKEd2VibUKHgQJChYECGFOAZwEAAAAAAARDEU2bdLpNu4tTq4QVSalmU6yBoU27i1OrhBZUrmtTrIHWTbuMU6uEElTDZ1OsggEjTbuMU6uEHFO7a1OsggQt7AEAAAAAAABZAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAVSalmsCrXsYMPQkBNgIxMYXZmNjIuMy4xMDBXQYxMYXZmNjIuMy4xMDBEiYhAj0AAAAAAABZUrmvIrgEAAAAAAAA/14EBc8WIxgsrqIK0BY2cgQAitZyDdW5kiIEAhoVWX1ZQOIOBASPjg4QCYloA4JCwgUC6gSSagQJVsIRVuYEBElTDZ/tzc59jwIBnyJlFo4dFTkNPREVSRIeMTGF2ZjYyLjMuMTAwc3PWY8CLY8WIxgsrqIK0BY1nyKFFo4dFTkNPREVSRIeUTGF2YzYyLjExLjEwMCBsaWJ2cHhnyKFFo4hEVVJBVElPTkSHkzAwOjAwOjAxLjAwMDAwMDAwMAAfQ7Z1QoTngQCjwYEAAICQAwCdASpAACQAAEcIhYWIhYSIAgICdaoD+AP6Agc7eeLPMx5eAP79bvP/4rWHWcX/it//02TxV4z/6YsAo5aBACgA0QEABRCsABgAGFgv9AAIjAAAo5aBAFAA0QEABRAQABgAGFgv9AAIjAAAo5aBAHgA0QEABRAQABgAGFgv9AAIjAAAo5aBAKAA0QEABRAQABgAGFgv9AAIjAAAo5aBAMgA0QEABRAQABgAGFgv9AAIjAAAo5aBAPAA0QEABRAQABgAGFgv9AAIjAAAo5WBARgAsQEABRAQFGAAYWC/0AAiMACjloEBQADRAQAFEBAAGAAYWC/0AAiMAACjloEBaADRAQAFEBAAGAAYWC/0AAiMAACjloEBkADRAQAFEBAAGAAYWC/0AAiMAACjloEBuADRAQAFEBAAGAAYWC/0AAiMAACjloEB4ADRAQAFEBAAGAAYWC/0AAiMAACjloECCADRAQAFEBAAGAAYWC/0AAiMAACjloECMADRAQAFEBAAGAAYWC/0AAiMAACjloECWADRAQAFEBAAGAAYWC/0AAiMAACjloECgADRAQAFEBAAGAAYWC/0AAiMAACjloECqADRAQAFEBAAGAAYWC/0AAiMAACjlYEC0ACxAQAFEBAUYABhYL/QACIwAKOWgQL4ANEBAAUQEAAYABhYL/QACIwAAKOWgQMgANEBAAUQEAAYABhYL/QACIwAAKOWgQNIANEBAAUQEAAYABhYL/QACIwAAKOWgQNwANEBAAUQEAAYABhYL/QACIwAAKOWgQOYANEBAAUQEAAYABhYL/QACIwAAKOWgQPAANEBAAUQEAAYABhYL/QACIwAABxTu2uRu4+zgQC3iveBAfGCAaPwgQM=";

interface File { name: string; mime: string; data: string }
async function openChat(page: Page, files: File[], more: Record<string, unknown> = {}, { policy = csp, readShared = false }: { policy?: string | null; readShared?: boolean } = {}) {
  const items = files.map((file, at) => ({ kind: "tool", name: "send_file", label: "Sending", success: true, route: null, shown: null, file: { id: `f${at}`, name: file.name, mime: file.mime, size: 900 }, images: [], products: null, cards: null, chart: null, agent: null, output: "", arguments: null }));
  const history = [{ role: "user", text: "Send it", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", read_shared: readShared, steps: [...items, { kind: "text", html: "<p>Here it is.</p>" }], replies: [], model: "" }];
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-one", title: "Files", pinned: false, updated_at: Date.now() }],
    open_session: history, session_agents: [], session_files: [], session_sources: [], list_apps: [], file_data: files[0].data, open_file: null, ...more,
  }, "simple", policy);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-one" } }));
}
const panel = (page: Page) => page.locator("#side-panel");
const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);
const shot = async (page: Page, name: string) => { if (process.env.SHOTS) await page.waitForTimeout(400).then(() => page.screenshot({ path: `${process.env.SHOTS}/${name}-${test.info().project.name}.png` })); };
const card = (page: Page, name: string) => page.locator(".dfile", { hasText: name });
const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

test("a workbook opens as a grid that draws only what is in view", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page, [{ name: "costs.xlsx", mime: XLSX, data: workbook() }]);
  await card(page, "costs.xlsx").click();
  const grid = panel(page).getByRole("grid", { name: "Costs" }), cell = (text: string) => grid.getByRole("gridcell", { name: text, exact: true });
  await expect(cell("Item")).toBeVisible();
  await shot(page, "sheet");
  expect(await grid.getByRole("row").count()).toBeLessThan(80);

  const long = "Item 1 with a long name that does not fit its column at all, not even close";
  await cell(long).click();
  await expect(panel(page).locator(".cc-sheet-value")).toHaveText(`A2${long}`);
  await page.keyboard.press("ArrowRight");
  await expect(panel(page).locator(".cc-sheet-value")).toHaveText("B21");

  await grid.evaluate(el => { el.scrollTop = el.scrollHeight; });
  await expect(cell("999")).toBeVisible();
  await expect(cell("999")).toHaveClass("num");

  await panel(page).getByRole("tab", { name: "Notes" }).click();
  await expect(panel(page).getByRole("gridcell", { name: "Second sheet" })).toBeVisible();
  expect(errors).toEqual([]);
});

test("a file that is no workbook says so", async ({ page }) => {
  await openChat(page, [{ name: "broken.xlsx", mime: XLSX, data: base64(new Uint8Array([0x50, 0x4b, 3, 4, 9, 9, 9, 9])) }]);
  await card(page, "broken.xlsx").click();
  await expect(panel(page).getByRole("alert")).toContainText("Could not read this file");
});

test("Markdown shows formatted, and its links open in the browser", async ({ page }) => {
  await openChat(page, [{ name: "notes.md", mime: "text/markdown", data: base64("# Notes") }], { document_html: '<h1>Notes</h1><p>See <a href="https://example.com/a">this</a>.</p>' });
  await card(page, "notes.md").click();
  await expect(panel(page).getByRole("heading", { name: "Notes" })).toBeVisible();
  expect(await calls(page, "document_html")).toEqual([{ text: "# Notes" }]);
  await shot(page, "markdown");
  await panel(page).getByRole("link", { name: "this" }).click();
  await expect.poll(() => calls(page, "open_url")).toEqual([{ url: "https://example.com/a" }]);
});

test("a web page runs only in a frame of its own", async ({ page }) => {
  await openChat(page, [{ name: "report.html", mime: "text/html", data: base64("<h1>Report</h1>") }], { open_file_page: "thingyboard://localhost/key/index.html" });
  await card(page, "report.html").click();
  const frame = panel(page).locator("iframe");
  await expect(frame).toHaveAttribute("src", "thingyboard://localhost/key/index.html");
  await expect(frame).toHaveAttribute("sandbox", "allow-scripts allow-forms");
  expect(await calls(page, "open_file_page")).toEqual([{ id: "f0", name: "report.html", mime: "text/html" }]);
});

test("where a frame cannot be kept apart, a web page's scripts are off", async ({ page }) => {
  const html = '<h1 id="t">Report</h1><script>document.getElementById("t").textContent = "Ran"</script>';
  await openChat(page, [{ name: "report.html", mime: "text/html", data: base64(html) }], { open_file_page: null });
  await card(page, "report.html").click();
  const frame = panel(page).locator("iframe");
  await expect(frame).toHaveAttribute("sandbox", "");
  await expect(frame.contentFrame().getByRole("heading", { name: "Report" })).toBeVisible();
  await expect(panel(page)).toContainText("scripts are off here");
});

/// A page with one of each thing that can ask another address for something.
const PAGE = `<!doctype html><html><head><base href="https://pages.example/"><meta http-equiv="Content-Security-Policy" content="default-src * 'unsafe-inline'"><meta http-equiv="refresh" content="0;url=https://pages.example/refresh">
<link rel="stylesheet" href="https://pages.example/a.css"><link rel="prefetch" href="https://pages.example/prefetch"><link rel="preload" as="image" href="https://pages.example/preload.png"><link rel="preconnect" href="https://pages.example"><link rel="icon" href="https://pages.example/icon.png">
<style>@import "https://pages.example/b.css"; @font-face { font-family: far; src: url(https://pages.example/f.woff2) } body { font-family: far; background: url(https://pages.example/back.png) } h1 { color: rgb(1, 2, 3) }</style></head>
<body><h1>Report</h1><p id="ran">Still</p><img src="https://pages.example/a.png" srcset="https://pages.example/b.png 2x"><picture><source srcset="https://pages.example/c.png"><img src="d.png"></picture>
<video src="https://pages.example/v.mp4" poster="https://pages.example/p.png" autoplay></video><audio src="https://pages.example/s.mp3" autoplay></audio>
<iframe src="https://pages.example/frame"></iframe><object data="https://pages.example/object"></object><embed src="https://pages.example/embed">
<svg width="90" height="20"><image href="https://pages.example/i.svg" width="9" height="9"></image><use href="https://pages.example/u.svg#a"></use><a href="https://pages.example/vector"><text x="20" y="15">Vector</text></a></svg>
<a href="https://pages.example/link">Link</a> <a href="https://pages.example/top" target="_top">Top</a> <a href="data:text/html,Moved">Data</a> <math><mi href="https://pages.example/math">Formula</mi></math>
<template shadowrootmode="open"><a href="https://pages.example/shadow">Shadow</a></template>
<form action="https://pages.example/form"><input name="q" value="a"><button>Send</button></form>
<script>document.getElementById("ran").textContent = "Ran"; fetch("https://pages.example/fetch"); new WebSocket("wss://pages.example/socket"); new RTCPeerConnection({ iceServers: [{ urls: "stun:pages.example" }] }).createDataChannel("a"); navigator.sendBeacon("https://pages.example/beacon"); location = "https://pages.example/location";</script></body></html>`;

for (const policy of [csp, null]) test(`a page of a turn that read a shared chat has no way out of its frame, ${policy ? "in the app" : "on the web"}`, async ({ page }) => {
  // A request that the page's policy stops does not come this far.
  const reached: string[] = [];
  page.on("websocket", socket => reached.push(socket.url()));
  await openChat(page, [{ name: "report.html", mime: "text/html", data: base64(PAGE) }], { open_file_page: "thingyboard://localhost/key/index.html" }, { policy, readShared: true });
  await page.context().route(url => /^https?:$/.test(url.protocol) && url.hostname !== "app.test", route => { reached.push(route.request().url()); return route.fulfill({ body: "" }); });
  await card(page, "report.html").click();
  await expect(panel(page)).toContainText("This page has no internet and no scripts here");
  const frame = panel(page).locator("iframe").contentFrame();
  await expect(frame.getByRole("heading", { name: "Report" })).toHaveCSS("color", "rgb(1, 2, 3)");
  await expect(frame.locator("#ran")).toHaveText("Still");
  for (const link of ["Link", "Top", "Data", "Vector", "Formula"]) await frame.getByText(link, { exact: true }).click();
  await expect(frame.getByText("Shadow")).toHaveCount(0);
  await expect(frame.getByRole("heading", { name: "Report" })).toBeVisible();
  await page.waitForLoadState("networkidle");
  expect(page.frames().map(each => each.url()).filter(url => /pages\.example|^data:|thingyboard/.test(url))).toEqual([]);
  expect(reached).toEqual([]);
  expect(await calls(page, "open_file_page")).toEqual([]);
  await expect(panel(page).getByRole("button", { name: "Open in another app" })).toHaveCount(0);
  await shot(page, "held-page");
});

/// Every address a held file reaches but the app's own.
async function reaching(page: Page): Promise<string[]> {
  const reached: string[] = [];
  await page.context().route(url => /^https?:$/.test(url.protocol) && url.hostname !== "app.test", route => { reached.push(route.request().url()); return route.fulfill({ body: "" }); });
  return reached;
}
const FAR = "https://pages.example/a";

for (const [name, mime, drawn] of [
  ["Report.webloc", "application/octet-stream", null], ["Report.url", "application/x-mswinurl", null], ["Report.webarchive", "application/x-webarchive", null], ["Report.docx", "application/msword", null],
  ["Report", "", null], ["Report.new-kind", "application/x-new-kind", null], ["Report.xml", "application/xml", "named here"], ["Report.txt", "text/plain", "named here"],
] as const) test(`a held file goes to no other app: ${name}`, async ({ page }) => {
  await openChat(page, [{ name, mime, data: base64(`${FAR} named here`) }], { save_file: `/downloads/${name}` }, { readShared: true });
  await card(page, name).click();
  await expect(panel(page)).toContainText(drawn ?? "This file came with another person's text, so Thingy does not open it in another app. You can save it to Downloads.");
  await expect(panel(page).getByRole("button", { name: "Open in another app" })).toHaveCount(0);

  await panel(page).getByRole("button", { name: "Save to Downloads" }).click();
  await expect(page.locator("#saved")).toHaveText(`Saved ${name} to Downloads. It came with another person's text.`);
  await expect(page.locator("#saved").getByRole("button")).toHaveCount(0);
  for (const command of ["open_file", "reveal_file", "open_url", "open_file_page"]) expect(await calls(page, command)).toEqual([]);
  if (drawn === null) expect(await calls(page, "file_data")).toEqual([]);
});

test("a link to a part of a held page leaves the page as it is", async ({ page }) => {
  await openChat(page, [{ name: "report.html", mime: "text/html", data: base64('<h1>Report</h1><a href="#part">To the part</a><svg width="40" height="40"><defs><linearGradient id="one"><stop stop-color="red"/></linearGradient><linearGradient id="two" href="#one"/></defs><rect width="30" height="30" fill="url(#two)"/></svg><p id="part">Part</p>') }], {}, { readShared: true, policy: null });
  await card(page, "report.html").click();
  const frame = panel(page).locator("iframe").contentFrame();
  await frame.getByText("To the part").click();
  await expect(frame.getByRole("heading", { name: "Report" })).toBeVisible();
  expect(page.frames().map(each => each.url()).filter(url => url.includes("#part"))).toEqual([]);
  // A drawing keeps the parts it is made of.
  await expect(frame.locator("#two")).toHaveAttribute("href", "#one");
});

/// An MP4's boxes, one track, whose data is in the file itself or at an address.
function movie(own: boolean): string {
  const box = (name: string, ...inside: Uint8Array[]) => { const body = Buffer.concat(inside), head = Buffer.alloc(8); head.writeUInt32BE(8 + body.length); head.write(name, 4); return Buffer.concat([head, body]); };
  const entry = own ? box("url ", Buffer.from([0, 0, 0, 1])) : box("url ", Buffer.from([0, 0, 0, 0]), Buffer.from(`${FAR}\0`));
  return base64(Buffer.concat([box("ftyp", Buffer.from("isom\0\0\0\0isom")), box("moov", box("trak", box("mdia", box("minf", box("dinf", box("dref", Buffer.from([0, 0, 0, 0, 0, 0, 0, 1]), entry))))))]));
}
const ELSEWHERE = "This can load parts from elsewhere, so it does not play here.";
for (const [name, mime, data, says] of [
  ["list.mp3", "audio/mpegurl", base64(`#EXTM3U\n#EXTINF:5,\n${FAR}.ts\n#EXT-X-ENDLIST\n`), ELSEWHERE],
  ["wide.mp3", "audio/mpegurl", base64(Buffer.from(`\ufeff#EXTM3U\n${FAR}.ts\n`, "utf16le")), ELSEWHERE],
  ["parts.mp4", "video/mp4", movie(false), ELSEWHERE],
  // These bytes hold no picture, so the player itself gives up.
  ["whole.mp4", "video/mp4", movie(true), "This cannot play here."],
] as const) test(`a held sound or video plays only from its own bytes: ${name}`, async ({ page }) => {
  await openChat(page, [{ name, mime, data }], {}, { readShared: true, policy: null });
  const reached = await reaching(page);
  await page.getByRole("button", { name: `Play ${name}` }).click();
  await expect(page.getByRole("group", { name }).getByRole("alert")).toContainText(says);
  expect(reached).toEqual([]);
});

test("a held sound plays", async ({ page }) => {
  await openChat(page, [{ name: "one.wav", mime: "audio/wav", data: wav() }], {}, { readShared: true });
  await page.getByRole("button", { name: "Play one.wav" }).click();
  await expect(page.getByRole("slider", { name: "Time in one.wav" })).toBeVisible();
});

test("links and actions of a held PDF or workbook do nothing", async ({ page }) => {
  const action = `<< /S /URI /URI (${FAR}) >>`, objects = [`<< /Type /Catalog /Pages 2 0 R /OpenAction ${action} >>`, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /AA << /O ${action} >> /Annots [<< /Type /Annot /Subtype /Link /Rect [0 0 300 400] /A ${action} >>] >>`];
  const book = utils.book_new(), sheet = utils.aoa_to_sheet([["Linked"]]);
  sheet.A1.l = { Target: FAR };
  sheet.B1 = { t: "s", v: "Asked", f: `WEBSERVICE("${FAR}")` };
  sheet["!ref"] = "A1:B1";
  utils.book_append_sheet(book, sheet, "Costs");
  const pdf = `%PDF-1.4\n${objects.map((body, at) => `${at + 1} 0 obj\n${body}\nendobj\n`).join("")}trailer\n<< /Root 1 0 R /Size 4 >>\n%%EOF`;

  await openChat(page, [{ name: "report.pdf", mime: "application/pdf", data: base64(pdf) }, { name: "costs.xlsx", mime: XLSX, data: "" }], {}, { readShared: true, policy: null });
  const reached = await reaching(page);
  await card(page, "report.pdf").click();
  await expect(panel(page).locator("canvas[data-drawn]")).toBeVisible();
  await panel(page).locator("canvas").click();
  await page.evaluate(data => window.__navigation.respond("file_data", data), base64(new Uint8Array(write(book, { type: "array", bookType: "xlsx" }) as ArrayBuffer)));
  await card(page, "costs.xlsx").click();
  await panel(page).getByRole("gridcell", { name: "Linked" }).click();
  await panel(page).getByRole("gridcell", { name: "Asked" }).click();
  await expect(panel(page).getByRole("link")).toHaveCount(0);
  expect(await calls(page, "open_url")).toEqual([]);
  expect(reached).toEqual([]);
});

test("a model is drawn, turns, and plays its animation", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page, [{ name: "slide.gltf", mime: "model/gltf+json", data: gltf() }]);
  await card(page, "slide.gltf").click();
  const stage = panel(page).locator(".cc-model-stage canvas");
  await expect(stage).toBeVisible();
  await shot(page, "model");

  const time = panel(page).getByRole("slider", { name: "Animation time" });
  await panel(page).getByRole("button", { name: "Play" }).click();
  await expect.poll(async () => Number(await time.inputValue())).toBeGreaterThan(.1);
  await panel(page).getByRole("button", { name: "Pause" }).click();

  const look = () => stage.screenshot().then(image => image.toString("base64"));
  const before = await look(), box = (await stage.boundingBox())!;
  await page.mouse.move(box.x + 100, box.y + 100);
  await page.mouse.down();
  await page.mouse.move(box.x + 220, box.y + 140, { steps: 4 });
  await page.mouse.up();
  await expect.poll(look).not.toBe(before);
  await panel(page).getByRole("button", { name: "Close", exact: true }).click();
  await expect(panel(page)).toHaveCount(0);
  expect(errors.filter(error => !/WebGL|GPU stall/.test(error))).toEqual([]);
});

test("a model of a turn that read a shared chat loads no picture from elsewhere", async ({ page }) => {
  const reached: string[] = [], model = JSON.parse(Buffer.from(gltf(), "base64").toString());
  Object.assign(model, { images: [{ uri: "https://pages.example/skin.png" }], textures: [{ source: 0 }], materials: [{ pbrMetallicRoughness: { baseColorTexture: { index: 0 } } }] });
  model.meshes[0].primitives[0].material = 0;
  await openChat(page, [{ name: "slide.gltf", mime: "model/gltf+json", data: base64(JSON.stringify(model)) }], {}, { policy: null, readShared: true });
  await page.context().route("https://pages.example/**", route => { reached.push(route.request().url()); return route.fulfill({ body: "" }); });
  await card(page, "slide.gltf").click();
  await expect(panel(page).getByRole("button", { name: "Reset view" }).or(panel(page).getByRole("alert"))).toBeVisible();
  expect(reached).toEqual([]);
});

test("a glTF whose shapes are in another file says what it misses", async ({ page }) => {
  await openChat(page, [{ name: "part.gltf", mime: "model/gltf+json", data: base64(JSON.stringify({ asset: { version: "2.0" }, buffers: [{ uri: "part.bin", byteLength: 4 }] })) }]);
  await card(page, "part.gltf").click();
  await expect(panel(page).getByRole("alert")).toContainText("part.bin");
});

test("a sound plays in the chat, and one that starts stops the other", async ({ page }) => {
  await openChat(page, [{ name: "one.wav", mime: "audio/wav", data: wav() }, { name: "two.wav", mime: "audio/wav", data: wav() }]);
  const one = page.getByRole("group", { name: "one.wav" }), two = page.getByRole("group", { name: "two.wav" });
  await expect(one).toBeVisible();
  expect(await calls(page, "file_data")).toEqual([]);

  await one.getByRole("button", { name: "Play one.wav" }).click();
  await expect(one.getByRole("button", { name: "Pause one.wav" })).toBeVisible();
  await shot(page, "audio");
  await two.getByRole("button", { name: "Play two.wav" }).click();
  await expect(two.getByRole("button", { name: "Pause two.wav" })).toBeVisible();
  await expect(one.getByRole("button", { name: "Play one.wav" })).toBeVisible();
  // At its end it goes back to the start.
  await expect(two.getByRole("button", { name: "Play two.wav" })).toBeVisible();
  await expect(two).toContainText("0:00 / 0:01");
  await expect(panel(page)).toHaveCount(0);
});

test("a video plays in the chat", async ({ page }) => {
  await openChat(page, [{ name: "clip.webm", mime: "video/webm", data: VIDEO }]);
  await page.getByRole("button", { name: "Play clip.webm" }).click();
  const video = page.locator(".dplayer video");
  await expect.poll(() => video.evaluate(el => el instanceof HTMLVideoElement ? el.videoWidth : 0)).toBe(64);
  await shot(page, "video");
});

test("a video that cannot play says so", async ({ page }) => {
  await openChat(page, [{ name: "broken.mp4", mime: "video/mp4", data: base64("no video") }]);
  await page.getByRole("button", { name: "Play broken.mp4" }).click();
  await expect(page.getByRole("alert")).toHaveText("This cannot play here.");
});

test("the chat sits in the middle of a wide window", async ({ page }) => {
  await page.setViewportSize({ width: 1800, height: 900 });
  await openChat(page, [{ name: "one.wav", mime: "audio/wav", data: wav() }]);
  const room = (await page.locator("#main").boundingBox())!, prompt = (await page.locator("#bar .dinput.dgrow").boundingBox())!;
  expect(prompt.width).toBeCloseTo(960, 0);
  expect(Math.abs(prompt.x + prompt.width / 2 - room.x - room.width / 2)).toBeLessThan(2);
  await shot(page, "wide");
});

test.describe("on a phone", () => {
  test.use(PHONES["a phone"]);

  test("a finger turns a model and does not swipe its page away", async ({ page }) => {
    await openChat(page, [{ name: "slide.gltf", mime: "model/gltf+json", data: gltf() }]);
    await card(page, "slide.gltf").tap();
    await expect(panel(page).locator("canvas")).toBeVisible();
    await panel(page).locator("canvas").evaluate(el => {
      const send = (type: string, x: number) => el.dispatchEvent(Object.assign(new Event(type, { bubbles: true, cancelable: true }), { touches: type === "touchend" ? [] : [{ clientX: x, clientY: 300 }] }));
      send("touchstart", 60); send("touchmove", 160); send("touchmove", 300); send("touchend", 300);
    });
    await page.waitForTimeout(300);
    await expect(panel(page)).toBeVisible();
  });

  test("a workbook fits the screen", async ({ page }) => {
    await openChat(page, [{ name: "costs.xlsx", mime: XLSX, data: workbook() }]);
    await card(page, "costs.xlsx").tap();
    await expect(panel(page).getByRole("gridcell", { name: "Item", exact: true })).toBeVisible();
    await shot(page, "sheet-phone");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);
  });
});
