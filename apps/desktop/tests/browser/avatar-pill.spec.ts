import { readFile } from "node:fs/promises";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";

interface Stub { emit(name: string, payload: unknown): void; calls: { command: string; args: Record<string, unknown> }[] }
declare global { interface Window { __pill: Stub } }

/// The avatar's page on a stubbed native side, docked at the top of the screen in live mode.
async function openDocked(page: Page, live: unknown = null, notch: unknown = null) {
  const dist = fileURLToPath(new URL("../../dist/", import.meta.url));
  const types = new Map([[".html", "text/html"], [".js", "text/javascript"], [".css", "text/css"]]);
  await page.route("https://app.test/**", async route => {
    const path = resolve(dist, new URL(route.request().url()).pathname.replace(/^\/+/, ""));
    if (relative(dist, path).startsWith("..")) return route.fulfill({ status: 403 });
    try { await route.fulfill({ body: await readFile(path), contentType: types.get(extname(path)) ?? "application/octet-stream" }); }
    catch { await route.fulfill({ status: 404 }); }
  });
  await page.addInitScript(({ live, notch }) => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => { handlers.set(name, handler); return () => handlers.delete(name); };
    const calls: Stub["calls"] = [];
    window.__pill = { emit: (name, payload) => handlers.get(name)?.({ payload }), calls };
    const answers: Record<string, unknown> = {
      avatar_state: { tucked: false, bar: false, docked: true, notch, corner: { side: "right", edge: "bottom" }, goal: null, live },
      live_approval: [],
      list_apps: [],
    };
    Object.assign(window, { __TAURI__: {
      core: { invoke: async (command: string, args: Record<string, unknown> = {}) => { calls.push({ command, args }); return answers[command] ?? null; }, Channel: class {} },
      event: { listen },
      webviewWindow: { getCurrentWebviewWindow: () => ({ listen }) },
    } });
  }, { live, notch });
  await page.setViewportSize({ width: 640, height: 720 });
  await page.goto("https://app.test/avatar.html");
  await expect(page.locator("#robot")).toHaveCount(1);
  await expect.poll(() => page.evaluate(() => window.__pill.calls.some(c => c.command === "avatar_state"))).toBe(true);
}

const view = (over: Record<string, unknown>) => ({
  kind: "view", phase: "listening", words: "", partial: "", line: null, prev: null, step: null, speaking: false, pause_sends: true,
  session: "chat-1", title: null, hold_only: false, finishing: false, sheet: false, step_app: null, reply: "", rows: [], progress: null, sounds: true, ...over,
});

async function emit(page: Page, name: string, payload: unknown) {
  await page.evaluate(([n, p]) => window.__pill.emit(n as string, p), [name, payload] as const);
}

test("the capsule is as tall as the notch and keeps the notch's space empty in its middle", async ({ page }) => {
  await openDocked(page, view({ words: "Open my GitHub notifications please" }), { width: 200, height: 32 });
  const pill = page.locator("#pill");
  await expect.poll(() => pill.evaluate(el => el.clientHeight)).toBe(32);
  // The middle column is the notch, centred in the capsule.
  await expect.poll(() => pill.evaluate(el => {
    const box = el.getBoundingClientRect(), gap = el.querySelector(".lpnotch")?.getBoundingClientRect();
    return gap ? Math.round(gap.width) === 200 && Math.abs((gap.left + gap.right) / 2 - (box.left + box.right) / 2) <= 1 : false;
  })).toBe(true);

  await emit(page, "avatar-notch", null);
  await expect.poll(() => pill.evaluate(el => el.clientHeight)).toBe(24);
});

test("a reply's cards show as rows in the capsule, and its block is never shown as words", async ({ page }) => {
  const block = ["```openui", "root = Stack([picks])", "picks = Cards([a, b])", 'a = PlaceCard("Corner Cafe", "https://cafe.example.test", {address: "Main Street 5"})', 'b = ProductCard("Sunrise Tee", "https://shop.example.test/tee", {price: 45, currency: "EUR"})', "```"].join("\n");
  const pill = page.locator("#pill");

  await openDocked(page, view({ phase: "thinking", reply: `Try these.\n\n${block.slice(0, 60)}`, line: `Try these.\n\n${block.slice(0, 60)}` }));
  await expect(pill.locator("#reply")).toHaveText("Try these.");

  await openDocked(page, view({ reply: `Try these.\n\n${block}`, line: `Try these.\n\n${block}` }));
  await expect(pill.locator(".lprowitem")).toContainText(["Corner Cafe", "Sunrise Tee"]);
  await expect(pill.locator("#reply")).toHaveText("Try these.");
});
