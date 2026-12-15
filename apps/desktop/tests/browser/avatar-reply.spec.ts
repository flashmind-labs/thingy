import { readFile } from "node:fs/promises";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";

async function openAvatar(page: Page) {
  const dist = fileURLToPath(new URL("../../dist/", import.meta.url));
  await page.route("https://app.test/**", async route => {
    const path = resolve(dist, new URL(route.request().url()).pathname.replace(/^\/+/, ""));
    if (relative(dist, path).startsWith("..")) return route.fulfill({ status: 403 });
    try { await route.fulfill({ body: await readFile(path), contentType: extname(path) === ".html" ? "text/html" : extname(path) === ".js" ? "text/javascript" : "text/css" }); }
    catch { await route.fulfill({ status: 404 }); }
  });
  await page.addInitScript(() => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => { handlers.set(name, handler); return () => handlers.delete(name); };
    Object.assign(window, { __avatarEvent: (name: string, payload: unknown) => handlers.get(name)?.({ payload }), __TAURI__: {
      core: { invoke: async (command: string) => command === "live_approval" ? [] : null, Channel: class {} },
      event: { listen },
      webviewWindow: { getCurrentWebviewWindow: () => ({ listen }) },
    } });
  });
  await page.goto("https://app.test/avatar.html");
  await expect(page.locator("#robot")).toBeVisible();
}

const view = (page: Page, phase: string, line: string | null) => page.evaluate(([phase, line]) => (window as unknown as { __avatarEvent: (name: string, payload: unknown) => void }).__avatarEvent("live", { kind: "view", phase, words: "", line, step: null, speaking: false, title: null, finishing: false }), [phase, line] as const);

test("a reply streams into the bubble by the avatar and a click hides it once done", async ({ page }) => {
  await openAvatar(page);
  const say = page.locator("#say");
  await view(page, "thinking", "GitHub");
  await expect(say).toHaveText("GitHub");
  await view(page, "thinking", "GitHub is open.");
  await expect(say).toHaveText("GitHub is open.");
  // Live mode listens again and the reply stays until it is clicked away.
  await view(page, "listening", "GitHub is open.");
  await expect(say).toBeVisible();
  await say.click();
  await expect(say).toBeHidden();
});

test("a finished reply hides on its own", async ({ page }) => {
  await page.clock.install();
  await openAvatar(page);
  await view(page, "listening", "Two new notifications.");
  const say = page.locator("#say");
  await expect(say).toHaveText("Two new notifications.");
  await page.clock.fastForward(9000);
  await expect(say).toBeHidden();
});

test("docked at the top the reply shows on the capsule's card, not in a bubble by the avatar", async ({ page }) => {
  await openAvatar(page);
  await page.evaluate(() => (window as unknown as { __avatarEvent: (name: string, payload: unknown) => void }).__avatarEvent("avatar-docked", true));
  await view(page, "thinking", "GitHub is open.");
  await expect(page.locator("#robot")).toHaveAttribute("data-mood", "working");
  await expect(page.locator("#card #reply")).toHaveText("GitHub is open.");
  await expect(page.locator("#say")).toBeHidden();
  await expect(page.locator("#chip")).toHaveCount(0);
});
