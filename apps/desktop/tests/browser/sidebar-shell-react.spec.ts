import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const chats = [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: 1 }];
const reads = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "list_sessions").length);

test("sidebar navigation keeps focus and scroll while the chat list updates", async ({ page }) => {
  await openDesktop(page, { list_sessions: chats });
  const home = page.locator("#side").getByRole("button", { name: "New chat", exact: true }).first();
  await expect(home).toBeVisible();
  const scroll = await page.locator("#side-content").evaluate(element => { element.style.maxHeight = "80px"; element.scrollTop = 30; return element.scrollTop; });
  expect(scroll).toBeGreaterThan(0);
  await home.evaluate(element => (element as HTMLElement).focus({ preventScroll: true }));
  await home.evaluate(element => Reflect.set(window, "sidebarHome", element));
  const before = await reads(page);
  await page.evaluate(() => window.__navigation.emit("sessions-changed", null));
  await expect.poll(() => reads(page)).toBeGreaterThan(before);
  await expect(home).toBeFocused();
  expect(await page.locator("#side-content").evaluate(element => element.scrollTop)).toBe(scroll);
  expect(await home.evaluate(element => element === Reflect.get(window, "sidebarHome"))).toBe(true);
  const toggle = page.getByRole("button", { name: "Collapse sidebar" });
  await toggle.click();
  await expect(page.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
  await expect(home.locator("svg")).toBeVisible();
  await page.getByRole("button", { name: "Expand sidebar" }).click();
  await expect(home.getByText("New chat")).toBeVisible();
});

test("sidebar group rows keep focus on refresh", async ({ page }) => {
  await openDesktop(page, { list_sessions: chats });
  const settings = page.locator("#side .cc-grp.views").getByRole("button", { name: "Settings", exact: true });
  await expect(settings).toBeVisible();
  await settings.focus();
  await settings.evaluate(element => Reflect.set(window, "settingsRow", element));
  const before = await reads(page);
  await page.evaluate(() => window.__navigation.emit("sessions-changed", null));
  await expect.poll(() => reads(page)).toBeGreaterThan(before);
  await expect(settings).toBeFocused();
  expect(await settings.evaluate(element => element === Reflect.get(window, "settingsRow"))).toBe(true);
});

test("sidebar chat pin and context actions do not open the chat", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: 1 }] });
  const chat = page.locator("#side .cc-grp.chats .cc-chat").filter({ hasText: "Example chat" });
  await expect(chat).toBeVisible();
  await chat.getByRole("button", { name: "Pin to top" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "pin_session" && call.args.id === "chat-one" && call.args.pinned === true))).toBe(true);
  await expect(page.locator("#title")).toHaveText("New chat");
  await chat.getByRole("button", { name: "Example chat" }).click({ button: "right" });
  await expect(page.getByText("Rename…", { exact: true })).toBeVisible();
});

test("a stale running-chat read cannot replace a newer status", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: 1 }], list_groups: [], active_runs: [] });
  const row = page.locator("#side .cc-chat").filter({ has: page.getByRole("button", { name: "Example chat" }) });
  await expect(row).toBeVisible();
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    let reads = 0;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command !== "active_runs") return invoke<T>(command, args);
      const read = ++reads;
      Reflect.set(window, "runningReads", reads);
      if (read === 1) {
        await new Promise<void>(resolve => Reflect.set(window, "finishOldRunning", resolve));
        Reflect.set(window, "oldRunningDelivered", true);
      }
      return (read === 1 ? ["chat-one"] : []) as T;
    };
    window.__navigation.emit("sessions-changed", null);
  });
  await expect.poll(() => page.evaluate(() => Reflect.get(window, "runningReads"))).toBe(1);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "list_sessions").length)).toBeGreaterThan(1);
  await page.evaluate(() => window.__navigation.emit("sessions-changed", null));
  await expect.poll(() => page.evaluate(() => Reflect.get(window, "runningReads"))).toBeGreaterThan(1);
  await page.evaluate(() => Reflect.get(window, "finishOldRunning")());
  await expect.poll(() => page.evaluate(() => Reflect.get(window, "oldRunningDelivered"))).toBe(true);
  await page.evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => resolve())));
  await expect(row.locator(".cc-run")).toHaveCount(0);
  await expect(row.getByRole("button", { name: "Pin to top" })).toBeVisible();
});

test("running chats show turning spinners that pause while the window is hidden", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: 1 }], list_groups: [], active_runs: ["chat-one"] });
  const row = page.locator("#side .cc-chat").filter({ has: page.getByRole("button", { name: "Example chat" }) });
  await expect(row.locator(".cc-run")).toBeVisible();
  await expect(row.locator(".cc-run")).toHaveCSS("animation-name", "spin");
  await page.evaluate(() => document.documentElement.setAttribute("data-hidden", ""));
  await expect(row.locator(".cc-run")).toHaveCSS("animation-play-state", "paused");
});
