import { readFile } from "node:fs/promises";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import { pageErrors } from "./harness.ts";

interface Stub { emit(name: string, payload: unknown): void; calls: { command: string; args: Record<string, unknown> }[] }
declare global { interface Window { __panel: Stub } }

/// The live panel's page on a stubbed native side, as wide as its window.
async function openPanel(page: Page) {
  const dist = fileURLToPath(new URL("../../dist/", import.meta.url));
  const types = new Map([[".html", "text/html"], [".js", "text/javascript"], [".css", "text/css"]]);
  await page.route("https://app.test/**", async route => {
    const path = resolve(dist, new URL(route.request().url()).pathname.replace(/^\/+/, ""));
    if (relative(dist, path).startsWith("..")) return route.fulfill({ status: 403 });
    try { await route.fulfill({ body: await readFile(path), contentType: types.get(extname(path)) ?? "application/octet-stream" }); }
    catch { await route.fulfill({ status: 404 }); }
  });
  await page.addInitScript(() => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => { handlers.set(name, handler); return () => handlers.delete(name); };
    const calls: Stub["calls"] = [];
    window.__panel = { emit: (name, payload) => handlers.get(name)?.({ payload }), calls };
    Object.assign(window, { __TAURI__: {
      core: { invoke: async (command: string, args: Record<string, unknown> = {}) => { calls.push({ command, args }); return null; }, Channel: class {} },
      event: { listen },
      webviewWindow: { getCurrentWebviewWindow: () => ({ listen }) },
    } });
  });
  await page.setViewportSize({ width: 560, height: 160 });
  await page.goto("https://app.test/live-panel.html");
  await expect.poll(() => page.evaluate(() => window.__panel.calls.some(c => c.command === "live_panel_ready"))).toBe(true);
}

const view = (over: Record<string, unknown>) => ({
  kind: "view", phase: "listening", words: "", partial: "", line: null, prev: null, step: null, speaking: false, pause_sends: true,
  session: "chat-1", title: null, hold_only: false, finishing: false, sheet: false, ...over,
});

async function emit(page: Page, payload: unknown) {
  await page.evaluate(p => window.__panel.emit("live", p), payload);
}

test("the panel shows what the user says and Thingy's reply at once", async ({ page }) => {
  const errors = pageErrors(page);
  await openPanel(page);
  const you = page.locator("#you .lptext"), thingy = page.locator("#thingy .lptext");

  await emit(page, view({}));
  await expect(you).toHaveText("Start talking…");

  // Words still being heard show muted after the settled ones.
  await emit(page, view({ phase: "holding", words: "What's on my", partial: " calendar" }));
  await expect(you).toHaveText("What's on my calendar");
  await expect(you.locator(".pt")).toHaveText("calendar");

  await emit(page, { kind: "sent", session: "chat-1", text: "What's on my calendar today?", run: "run-1" });
  await emit(page, view({ phase: "thinking", step: "Reading your calendar" }));
  await expect(you).toHaveText("What's on my calendar today?");
  await expect(thingy).toHaveText("Reading your calendar");
  await expect(thingy).toHaveClass(/step/);

  await emit(page, view({ phase: "thinking", line: "Two meetings: design review at 10 and lunch with Sam at" }));
  await expect(thingy).toHaveText("Two meetings: design review at 10 and lunch with Sam at");
  await emit(page, view({ phase: "listening", line: "Two meetings: design review at 10 and lunch with Sam at 1." }));
  await expect(you).toHaveText("What's on my calendar today?");
  await expect(thingy).toHaveText("Two meetings: design review at 10 and lunch with Sam at 1.");

  // The window is fitted to the panel.
  await expect.poll(() => page.evaluate(() => window.__panel.calls.filter(c => c.command === "fit_live_panel").at(-1)?.args.height)).toBeGreaterThan(40);
  await page.evaluate(() => { document.documentElement.style.background = "#2a2e33"; });
  await page.locator(".lpwrap").screenshot({ path: process.env.LIVE_PANEL_PNG ?? test.info().outputPath("live-panel.png") });
  expect(errors).toEqual([]);
});

test("a click on the panel leaves live mode running; its button leaves", async ({ page }) => {
  await openPanel(page);
  await emit(page, view({ words: "open safari" }));
  await page.locator("#you").click();
  await page.locator("#thingy").click();
  expect(await page.evaluate(() => window.__panel.calls.map(c => c.command).filter(c => c === "leave_live_panel" || c === "cancel_live" || c === "live_tap"))).toEqual([]);
  await page.locator("#leave").click();
  await expect.poll(() => page.evaluate(() => window.__panel.calls.some(c => c.command === "leave_live_panel"))).toBe(true);

  await emit(page, { kind: "left", draft: null, session: null, quiet: false, failure: null });
  await expect(page.locator("#panel")).toHaveCount(0);
});
