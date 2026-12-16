import { readFile } from "node:fs/promises";
import { extname, isAbsolute, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import { pageErrors } from "./harness.ts";

interface OverlayHarness { emit(name: string, payload: unknown): void; calls: string[] }
declare global { interface Window { __overlay: OverlayHarness } }

/// Opens the overlay page `part` on a stubbed native side, the assistant at work on `goal` or idle.
async function openOverlay(page: Page, part: "ring" | "strip", goal: string | null) {
  const dist = fileURLToPath(new URL("../../dist/", import.meta.url));
  const types = new Map([[".html", "text/html"], [".js", "text/javascript"], [".css", "text/css"], [".webp", "image/webp"], [".woff2", "font/woff2"]]);
  await page.route("https://app.test/**", async route => {
    const path = resolve(dist, decodeURIComponent(new URL(route.request().url()).pathname).replace(/^\/+/, ""));
    const within = relative(dist, path);
    if (within.startsWith("..") || isAbsolute(within)) return route.fulfill({ status: 403 });
    try { await route.fulfill({ body: await readFile(path), contentType: types.get(extname(path)) ?? "application/octet-stream" }); }
    catch { await route.fulfill({ status: 404 }); }
  });
  await page.addInitScript(working => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => { handlers.set(name, handler); return () => handlers.delete(name); };
    // Work comes to the window by its label; a page that heard every window's events would see it twice.
    const everyWindow = async () => { throw new Error("the overlay listens to its own window only"); };
    const calls: string[] = [];
    window.__overlay = { emit: (name, payload) => handlers.get(name)?.({ payload }), calls };
    Object.assign(window, { __TAURI__: {
      core: { invoke: async (command: string) => { calls.push(command); return command === "desktop_work" ? working : null; }, Channel: class {} },
      event: { listen: everyWindow },
      webviewWindow: { getCurrentWebviewWindow: () => ({ listen }) },
    } });
  }, goal);
  await page.goto(`https://app.test/overlay.html?part=${part}`);
}

test("the strip shows the goal and Stop stops the assistant", async ({ page }) => {
  const errors = pageErrors(page);
  await openOverlay(page, "strip", null);
  await expect(page.locator("#strip")).toHaveCount(0);

  await page.evaluate(() => window.__overlay.emit("desktop-work", { kind: "begin", goal: "Book a table for two" }));
  await expect(page.locator("#strip")).toContainText("Thingy is working on:");
  await expect(page.locator("#strip")).toContainText("Book a table for two");
  await page.locator("#stop").click();
  await expect.poll(() => page.evaluate(() => window.__overlay.calls)).toContain("desktop_stop");

  await page.evaluate(() => window.__overlay.emit("desktop-work", { kind: "end" }));
  await expect(page.locator("#strip")).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("a paused strip has Continue, which lets the work go on", async ({ page }) => {
  const errors = pageErrors(page);
  await openOverlay(page, "strip", "Fill in the form");
  await expect(page.locator("#go-on")).toHaveCount(0);
  await page.evaluate(() => window.__overlay.emit("desktop-work", { kind: "paused" }));
  await expect(page.locator("#strip")).toContainText("type “go on”");
  await page.getByRole("button", { name: "Continue" }).click();
  await expect.poll(() => page.evaluate(() => window.__overlay.calls)).toContain("desktop_go_on");
  await page.evaluate(() => window.__overlay.emit("desktop-work", { kind: "begin", goal: "Fill in the form" }));
  await expect(page.locator("#go-on")).toHaveCount(0);
  await expect(page.locator("#stop")).toBeVisible();
  expect(errors).toEqual([]);
});

test("a strip that loads while the assistant works catches up", async ({ page }) => {
  await openOverlay(page, "strip", "Tidy the inbox");
  await expect(page.locator("#strip")).toContainText("Tidy the inbox");
});

test("the ring follows each click and lets clicks through", async ({ page }) => {
  const errors = pageErrors(page);
  await openOverlay(page, "ring", null);
  await page.evaluate(() => window.__overlay.emit("desktop-work", { kind: "point", x: 5, y: 5 }));
  await expect(page.locator("#spot")).toHaveCount(0);

  await page.evaluate(() => {
    window.__overlay.emit("desktop-work", { kind: "begin", goal: "Find the receipt" });
    window.__overlay.emit("desktop-work", { kind: "point", x: 320, y: 240 });
    // Not work: dropped.
    window.__overlay.emit("desktop-work", { kind: "point", x: "far", y: 0 });
  });
  const spot = page.locator("#spot");
  await expect(spot).toHaveAttribute("style", /translate\(320px, 240px\)/);
  await expect(page.locator(".wedge")).toBeVisible();
  expect(await page.evaluate(() => getComputedStyle(document.body).pointerEvents)).toBe("none");
  // The ring window has no strip and no Stop.
  await expect(page.locator("#stop")).toHaveCount(0);

  await page.evaluate(() => window.__overlay.emit("desktop-work", { kind: "point", x: 600, y: 80 }));
  await expect(spot).toHaveAttribute("style", /translate\(600px, 80px\)/);
  await page.evaluate(() => window.__overlay.emit("desktop-work", { kind: "end" }));
  await expect(page.locator("#spot")).toHaveCount(0);
  await expect(page.locator(".wedge")).toHaveCount(0);
  expect(errors).toEqual([]);
});
