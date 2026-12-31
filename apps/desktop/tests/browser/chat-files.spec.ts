import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import { utils, write } from "xlsx";
import { openDesktop, pageErrors, servePages } from "./harness.ts";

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

interface File { name: string; mime: string; data: string; opens?: boolean }
async function openChat(page: Page, files: File[], more: Record<string, unknown> = {}, { policy = csp, readShared = false }: { policy?: string | null; readShared?: boolean } = {}) {
  const items = files.map((file, at) => ({ kind: "tool", name: "send_file", label: "Sending", success: true, route: null, shown: null, file: { id: `f${at}`, name: file.name, mime: file.mime, size: 900, ...(file.opens ? { opens: true } : {}) }, images: [], products: null, cards: null, chart: null, agent: null, output: "", arguments: null }));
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

test("the side panel takes the width it is dragged to and keeps it", { tag: "@webkit" }, async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 800 });
  await openChat(page, [{ name: "notes.txt", mime: "text/plain", data: base64("Notes") }]);
  await card(page, "notes.txt").click();
  const grip = panel(page).getByRole("separator", { name: "Resize the side panel" });
  const width = () => panel(page).evaluate(el => (el as HTMLElement).offsetWidth);
  await expect.poll(width).toBe(588);

  const box = await grip.boundingBox();
  if (!box) throw new Error("The grip is not drawn");
  await page.mouse.move(box.x + 2, box.y + 200);
  await page.mouse.down();
  await page.mouse.move(box.x - 98, box.y + 200);
  await page.mouse.up();
  await expect.poll(width).toBe(688);

  await panel(page).getByRole("button", { name: "Close" }).click();
  await expect(panel(page)).toHaveCount(0);
  await card(page, "notes.txt").click();
  await expect.poll(width).toBe(688);

  await grip.dblclick();
  await expect.poll(width).toBe(588);
});

test("a web page runs only in a frame of its own", { tag: "@webkit" }, async ({ page }) => {
  await openChat(page, [{ name: "report.html", mime: "text/html", data: base64("<h1>Report</h1>") }], { open_file_page: "thingyboard://localhost/key/index.html" });
  await card(page, "report.html").click();
  const frame = panel(page).locator("iframe");
  await expect(frame).toHaveAttribute("src", "thingyboard://localhost/key/index.html");
  await expect(frame).toHaveAttribute("sandbox", "allow-scripts allow-forms");
  expect(await calls(page, "open_file_page")).toEqual([{ id: "f0", name: "report.html", mime: "text/html" }]);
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

test("a page of a turn that read a shared chat has no way out of its frame, in the app", async ({ page }) => {
  // A request that the page's policy stops does not come this far.
  const reached: string[] = [];
  page.on("websocket", socket => reached.push(socket.url()));
  await openChat(page, [{ name: "report.html", mime: "text/html", data: base64(PAGE) }], { open_file_page: "thingyboard://localhost/key/index.html" }, { policy: csp, readShared: true });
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

const FAR = "https://pages.example/a";

test("a held file goes to no other app", async ({ page }) => {
  const name = "Report.new-kind", mime = "application/x-new-kind";
  await openChat(page, [{ name, mime, data: base64(`${FAR} named here`) }], { save_file: `/downloads/${name}` }, { readShared: true });
  await card(page, name).click();
  await expect(panel(page)).toContainText("This file came with another person's text, so Thingy does not open it in another app. You can save it to Downloads.");
  await expect(panel(page).getByRole("button", { name: "Open in another app" })).toHaveCount(0);

  await panel(page).getByRole("button", { name: "Save to Downloads" }).click();
  await expect(page.locator("#saved")).toHaveText(`Saved ${name} to Downloads. It came with another person's text.`);
  await expect(page.locator("#saved").getByRole("button")).toHaveCount(0);
  for (const command of ["open_file", "reveal_file", "open_url", "open_file_page"]) expect(await calls(page, command)).toEqual([]);
  expect(await calls(page, "file_data")).toEqual([]);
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

const ARTIFACT_HTML = `<!doctype html><html><head><script src="thingy.js"></script></head>
<body><h1>Energy</h1><p id="ink"></p><a href="https://eia.gov/report">Source</a>
<script>
function showTheme() {
  document.getElementById("ink").textContent = getComputedStyle(document.documentElement).getPropertyValue("--thingy-ink").trim();
}
window.addEventListener("thingy-theme", showTheme);
</script></body></html>`;

test("an interactive page shows without HTML file framing, gets Thingy's theme, and hands off from the quick bar to the main window panel", async ({ page }) => {
  const mobileCsp: string = JSON.parse(readFileSync(new URL("../../../mobile/src-tauri/tauri.conf.json", import.meta.url), "utf8")).app.security.csp;
  await page.route("http://thingyboard.localhost/**", async route => {
    const script = new URL(route.request().url()).pathname.endsWith("/thingy.js");
    await route.fulfill(script
      ? { path: fileURLToPath(new URL("../../dist/dashboard-bridge.js", import.meta.url)), contentType: "text/javascript" }
      : { body: ARTIFACT_HTML, contentType: "text/html" });
  });

  const fileName = "Energy production 1965-2024.html";
  await openChat(page, [{ name: fileName, mime: "text/html", data: base64(ARTIFACT_HTML), opens: true }], {
    open_file_page: "http://thingyboard.localhost/key/index.html",
  }, { policy: mobileCsp });

  const pageCard = page.locator(".dfile.dpage");
  await expect(pageCard).toContainText("Energy production 1965-2024");
  await expect(pageCard).toContainText("Interactive view");
  await expect(pageCard).not.toContainText(".html");
  await expect(pageCard).not.toContainText("HTML");
  await expect(page.locator(".dfsave")).toHaveCount(0);

  await pageCard.click();
  await expect(pageCard).toContainText("Showing in side panel");
  await expect(panel(page).locator(".cc-beside-head")).toContainText("Energy production 1965-2024");
  await expect(panel(page).locator(".cc-beside-head")).not.toContainText(".html");
  await expect(panel(page).locator(".cc-beside-head")).not.toContainText("HTML");

  const frame = page.frameLocator("iframe.cc-beside-web.artifact");
  await expect(frame.locator("#ink")).not.toHaveText("");
  await frame.getByRole("link", { name: "Source" }).click();
  await expect.poll(() => calls(page, "open_url")).toEqual([{ url: "https://eia.gov/report" }]);

  // Opening the card in the quick bar hands the chat and page to the main window's right panel.
  await panel(page).getByRole("button", { name: "Close" }).click();
  const quickBar = await page.context().newPage();
  await servePages(quickBar, mobileCsp);
  const history = [{
    role: "user", text: "Chart energy", at: 1, images: [], model: "", thinking: "",
  }, {
    role: "assistant", read_shared: false,
    steps: [{
      kind: "tool", name: "send_file", label: "Showing Energy production 1965-2024…", success: true,
      route: null, shown: null,
      file: { id: "f0", name: fileName, mime: "text/html", size: 900, opens: true },
      images: [], products: null, cards: null, chart: null, agent: null, output: "", arguments: null,
    }],
    replies: [], model: "",
  }];
  await quickBar.addInitScript(initial => {
    const callsList: { command: string; args: Record<string, unknown> }[] = [];
    const handlers = new Map<string, Set<(event: { payload: unknown }) => void>>();
    Object.defineProperty(window, "__barCalls", { value: () => callsList });
    Object.defineProperty(window, "__barEmit", { value: (name: string, payload: unknown) => { for (const fn of handlers.get(name) ?? []) fn({ payload }); } });
    Object.defineProperty(window, "__TAURI_INTERNALS__", { value: { transformCallback: () => 1, unregisterCallback() {} } });
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => {
      let set = handlers.get(name);
      if (!set) { set = new Set(); handlers.set(name, set); }
      set.add(handler);
      return () => { set?.delete(handler); };
    };
    Object.defineProperty(window, "__TAURI__", {
      value: {
        core: {
          async invoke(command: string, args: Record<string, unknown> = {}) {
            callsList.push({ command, args });
            return structuredClone(initial[command] ?? null);
          },
          Channel: class { id = 0; onmessage(): void {} },
        },
        event: { async emit() {}, listen },
        webviewWindow: { getCurrentWebviewWindow: () => ({ listen, async setTheme() {}, async theme() { return null; } }) },
      },
    });
  }, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: "chat-one" },
    list_sessions: [{ id: "chat-one", title: "Energy", pinned: false, updated_at: Date.now() }],
    open_session: history,
    session_agents: [],
    session_files: [],
    session_sources: [],
    list_apps: [],
  } as Record<string, unknown>);
  await quickBar.goto("https://app.test/index.html");
  await quickBar.evaluate(() => (window as unknown as { __barEmit(name: string, payload: unknown): void }).__barEmit("bar-shown", "open"));
  const barCard = quickBar.locator(".dfile.dpage", { hasText: "Energy production 1965-2024" });
  await expect(barCard).toBeVisible();
  await barCard.click();

  const barCalls = await quickBar.evaluate(() => (window as unknown as { __barCalls(): { command: string; args: Record<string, unknown> }[] }).__barCalls());
  const handoff = barCalls.find(call => call.command === "center_open");
  expect(handoff?.args).toEqual({
    target: {
      chat: {
        session: "chat-one",
        panel: { id: "f0", name: fileName, mime: "text/html", size: 900, opens: true, held: false },
      },
    },
  });
  expect(barCalls.filter(call => call.command === "open_file")).toEqual([]);
  await quickBar.close();

  await page.evaluate(target => window.__navigation.open(target as never), (handoff!.args as { target: unknown }).target);
  await expect(panel(page).locator(".cc-beside-head")).toContainText("Energy production 1965-2024");
});

const SHORT_RUST = [
  "fn add(a: i32, b: i32) -> i32 {",
  "    a + b",
  "}",
].join("\n");

const LONG_RUST = [
  "pub async fn parse_config(raw: &str) -> Result<ServerConfig, ConfigError> {",
  "    let trimmed = raw.trim();",
  "    if trimmed.is_empty() {",
  "        return Err(ConfigError::Empty);",
  "    }",
  "    let mut host = \"127.0.0.1\".to_owned();",
  "    let mut port: u16 = 8080;",
  "    for line in trimmed.lines() {",
  "        let Some((key, value)) = line.split_once('=') else { continue };",
  "        match key.trim() {",
  "            \"host\" => host = value.trim().to_owned(),",
  "            \"port\" => port = value.trim().parse().map_err(|_| ConfigError::InvalidPort)?,",
  "            _ => {}",
  "        }",
  "    }",
  "    Ok(ServerConfig { host, port })",
  "}",
].join("\n");

test("short code blocks stay inline with syntax highlighting while 15+ line blocks render as right-panel code artifacts", async ({ page }) => {
  const esc = (text: string) => text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
  const replyHtml = `<p>Here is a helper and the parser:</p><pre><code class="language-rust">${esc(SHORT_RUST)}\n</code></pre><pre><code class="language-rust">${esc(LONG_RUST)}\n</code></pre>`;
  const history = [
    { role: "user", text: "Write a config parser in Rust", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", read_shared: false, steps: [{ kind: "text", html: replyHtml }], replies: [], model: "" },
  ];
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    list_sessions: [{ id: "chat-code", title: "Rust parser", pinned: false, updated_at: Date.now() }],
    open_session: history,
    session_agents: [],
    session_files: [],
    session_sources: [],
    list_apps: [],
    save_text: "/downloads/parse_config.rs",
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-code" } }));

  // Short (< 15 lines) block renders inline with language badge and syntax highlighting.
  const errors = pageErrors(page);
  const inlineBox = page.locator(".dcode-box");
  await expect(inlineBox).toHaveCount(1);
  await expect(inlineBox.locator(".dcode-lang")).toHaveText("Rust");
  await expect(inlineBox.locator(".hljs-keyword").first()).toHaveText("fn");

  // Re-patching the reply as more text arrives keeps the inline snippet intact without HierarchyRequestError.
  const updatedHistory = [
    history[0],
    {
      role: "assistant",
      read_shared: false,
      steps: [{ kind: "text", html: `${replyHtml}<p>Follow-up line after code.</p>` }],
      replies: [],
      model: "",
    },
  ];
  await page.evaluate(next => {
    window.__navigation.respond("open_session", next);
    window.__navigation.emit("sessions-changed", "chat-code");
  }, updatedHistory);
  await expect(page.locator("#body")).toContainText("Follow-up line after code.");
  await expect(inlineBox).toHaveCount(1);
  expect(errors).toEqual([]);

  // Long (15+ lines) block renders as a code artifact card and opens in the side panel.
  const artifactCard = page.locator(".dfile.dpage.dcode-card");
  await expect(artifactCard).toHaveCount(1);
  await expect(artifactCard).toContainText("parse_config");
  await expect(artifactCard).toContainText("Rust · 17 lines");

  await artifactCard.click();
  await expect(artifactCard).toContainText("Showing in side panel · 17 lines");
  await expect(panel(page).locator(".cc-beside-head")).toContainText("parse_config");
  await expect(panel(page).locator(".cc-beside-head")).toContainText("Rust · 17 lines");
  await expect(panel(page).locator(".cc-code-gutter")).toContainText("17");
  await expect(panel(page).locator(".cc-code-pre .hljs-keyword").first()).toHaveText("pub");

  await panel(page).getByRole("button", { name: "Save to Downloads" }).click();
  expect(await calls(page, "save_text")).toEqual([{ name: "parse_config.rs", text: LONG_RUST }]);

  // Quick bar handoff opens the main window with the code artifact open in the side panel.
  await panel(page).getByRole("button", { name: "Close" }).click();
  const quickBar = await page.context().newPage();
  await servePages(quickBar);
  await quickBar.addInitScript(initial => {
    const callsList: { command: string; args: Record<string, unknown> }[] = [];
    const handlers = new Map<string, Set<(event: { payload: unknown }) => void>>();
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => {
      let set = handlers.get(name);
      if (!set) { set = new Set(); handlers.set(name, set); }
      set.add(handler);
      return () => { set?.delete(handler); };
    };
    Object.defineProperty(window, "__barCalls", { value: () => callsList });
    Object.defineProperty(window, "__barEmit", { value: (name: string, payload: unknown) => { for (const fn of handlers.get(name) ?? []) fn({ payload }); } });
    Object.defineProperty(window, "__TAURI_INTERNALS__", { value: { transformCallback: () => 1, unregisterCallback() {} } });
    Object.defineProperty(window, "__TAURI__", {
      value: {
        core: {
          async invoke(command: string, args: Record<string, unknown> = {}) {
            callsList.push({ command, args });
            return structuredClone(initial[command] ?? null);
          },
          Channel: class { id = 0; onmessage(): void {} },
        },
        event: { async emit() {}, listen },
        webviewWindow: { getCurrentWebviewWindow: () => ({ listen, async setTheme() {}, async theme() { return null; } }) },
      },
    });
  }, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: "chat-code" },
    list_sessions: [{ id: "chat-code", title: "Rust parser", pinned: false, updated_at: Date.now() }],
    open_session: history,
    session_agents: [],
    session_files: [],
    session_sources: [],
    list_apps: [],
  } as Record<string, unknown>);
  await quickBar.goto("https://app.test/index.html");
  await quickBar.evaluate(() => (window as unknown as { __barEmit(name: string, payload: unknown): void }).__barEmit("bar-shown", "open"));
  const barCodeCard = quickBar.locator(".dfile.dpage.dcode-card", { hasText: "parse_config" });
  await expect(barCodeCard).toBeVisible();
  await barCodeCard.click();

  const barCalls = await quickBar.evaluate(() => (window as unknown as { __barCalls(): { command: string; args: Record<string, unknown> }[] }).__barCalls());
  const handoff = barCalls.find(call => call.command === "center_open");
  expect(handoff).toBeDefined();
  await quickBar.close();

  await page.evaluate(target => window.__navigation.open(target as never), (handoff!.args as { target: unknown }).target);
  await expect(panel(page).locator(".cc-beside-head")).toContainText("parse_config");
});

