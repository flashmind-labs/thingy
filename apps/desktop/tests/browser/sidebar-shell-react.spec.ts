import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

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
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: 1 }], active_runs: [] });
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

test("the archive icon beside New chat lists archived chats", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: 2 }, { id: "chat-old", title: "Old chat", pinned: true, updated_at: 1, archived: true }] });
  const group = page.locator("#side .cc-grp.chats");
  await expect(group.locator(".cc-chat")).toHaveText([/Example chat/]);
  await group.getByRole("button", { name: "Archived chats" }).click();
  await expect(group.locator(".cc-chat")).toHaveText([/Old chat/]);
  await expect(group.getByRole("button", { name: "Restore" })).toHaveCount(1);
  await group.getByRole("button", { name: "‹ Archived" }).click();
  await expect(group.locator(".cc-chat")).toHaveText([/Example chat/]);

  // Restoring the last archived chat returns to the open list.
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    let restored = false;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "archive_session" && args?.archived === false) {
        restored = true;
        window.__navigation.emit("sessions-changed", null);
      }
      if (command === "list_sessions" && restored) return [{ id: "chat-old", title: "Old chat", pinned: false, updated_at: 1 }] as T;
      return invoke<T>(command, args);
    };
  });
  await group.getByRole("button", { name: "Archived chats" }).click();
  await group.locator(".cc-chat").hover();
  await group.getByRole("button", { name: "Restore" }).click();
  await expect(group.getByRole("button", { name: "Chats", exact: true })).toBeVisible();
  await expect(group.locator(".cc-chat")).toHaveText([/Old chat/]);
});

test("the archive button stays put and the list slides when it switches", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-old", title: "Old chat", pinned: false, updated_at: 1, archived: true }] });
  const group = page.locator("#side .cc-grp.chats"), toggle = group.getByRole("button", { name: "Archived chats" });
  await expect(toggle).toBeVisible();
  await expect(group.locator(".cc-slide-in, .cc-slide-back")).toHaveCount(0);
  const before = await toggle.boundingBox();
  await toggle.click();
  await expect(group.locator(".cc-slide-in .cc-chat")).toHaveText([/Old chat/]);
  expect(await toggle.boundingBox()).toEqual(before);
  await toggle.click();
  await expect(group.locator(".cc-slide-back")).toHaveCount(1);
  expect(await toggle.boundingBox()).toEqual(before);
});

test("a pin shows before the server answers and goes back when refused", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: 1 }] });
  const open = page.locator("#side .cc-grp.chats .cc-chat"), pinned = page.locator("#side .cc-grp.pinned .cc-chat");
  await expect(open).toHaveCount(1);
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "pin_session") await new Promise<void>((_, reject) => Reflect.set(window, "refusePin", () => reject("no connection")));
      return invoke<T>(command, args);
    };
  });
  await open.getByRole("button", { name: "Pin to top" }).click();
  await expect(pinned).toHaveText([/Example chat/]);
  await expect(open).toHaveCount(0);
  await page.evaluate(() => Reflect.get(window, "refusePin")());
  await expect(page.getByText("Could not pin the chat")).toBeVisible();
  await expect(open).toHaveCount(1);
  await expect(pinned).toHaveCount(0);
});
