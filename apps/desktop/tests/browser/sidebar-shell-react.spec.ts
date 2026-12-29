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
  const open = page.locator("#side .cc-grp.chats .cc-chat"), pinned = page.locator("#side .cc-grp.chats .cc-chat.pinned");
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
  // It stays in the one list, now with a pin.
  await expect(open).toHaveCount(1);
  await page.evaluate(() => Reflect.get(window, "refusePin")());
  await expect(page.getByText("Could not pin the chat")).toBeVisible();
  await expect(open).toHaveCount(1);
  await expect(pinned).toHaveCount(0);
});

test("pinned chats head the one chat list, with a pin and their bot", async ({ page }) => {
  const now = Date.now();
  const bot = { id: "bot-a", name: "Researcher", description: "", instructions: "", avatar_color: "purple", enabled: true };
  const chat = (id: string, title: string, more: object = {}) => ({ id, title, pinned: false, archived: false, unread: false, bot_id: null, updated_at: now - 3_600_000, ...more });
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    list_bots: [bot],
    list_sessions: [
      chat("plain", "Tax questions", { updated_at: now }),
      chat("meal", "Weekly meal plan", { pinned: true, unread: true }),
      chat("trip", "Lisbon trip", { pinned: true, bot_id: "bot-a" }),
      chat("bot-chat", "Paper notes", { bot_id: "bot-a" }),
      chat("news", "Birthday gift ideas", { unread: true }),
    ],
  });
  const side = page.locator("#side"), rows = side.locator(".cc-grp.chats .cc-chat");
  await expect(rows.locator(".tt")).toHaveText(["Weekly meal plan", "Lisbon trip", "Tax questions", "Birthday gift ideas"]);
  await expect(side.getByRole("heading", { name: "Pinned" })).toHaveCount(0);
  await expect(side.locator(".cc-chat.pinned")).toHaveCount(2);
  await expect(rows.nth(1).getByTitle("Researcher")).toBeVisible();
  // A pinned chat that is read looks like any other: only its icon differs.
  const looks = await rows.evaluateAll(all => all.map(row => [".tt", ".sidebar-icon svg"].map(part => {
    const style = getComputedStyle(row.querySelector(part)!);
    return `${style.color} ${style.fontWeight}`;
  })));
  expect(looks[1]).toEqual(looks[2]);
  const left = await rows.locator(".tt").evaluateAll(all => all.map(el => Math.round(el.getBoundingClientRect().left)));
  expect(new Set(left).size).toBe(1);
});

test("the Bots section resizes from its top edge, keeps its height, and resets", async ({ page }) => {
  const responses = {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    list_bots: Array.from({ length: 12 }, (_, i) => ({ id: `bot-${i}`, name: `Bot ${i}`, description: "", instructions: "", avatar_color: "purple", enabled: true })),
    list_sessions: Array.from({ length: 30 }, (_, i) => ({ id: `chat-${i}`, title: `Chat ${i}`, pinned: false, updated_at: 100 - i })),
  };
  // Tall enough that the bots' edge has room to go down.
  await page.setViewportSize({ width: 1280, height: 1100 });
  await openDesktop(page, responses);
  const list = page.locator("#side .cc-side-list"), bots = list.locator(".cc-grp.bots"), chats = list.locator(".cc-chat-scroll");
  const grip = page.getByRole("separator", { name: "Resize the bots" });
  const top = () => bots.evaluate(el => Math.round(el.getBoundingClientRect().top));
  const height = (of: typeof chats) => of.evaluate(el => el.clientHeight);
  const drag = async (by: number) => {
    const box = await grip.boundingBox();
    if (!box) throw new Error("no grip");
    const x = box.x + box.width / 2, y = box.y + box.height / 2;
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x, y + by, { steps: 4 });
    await page.mouse.up();
  };
  await expect(bots.locator(".cc-bot-row")).toHaveCount(12);
  const start = await top(), shown = await height(chats);

  // Up: the edge follows the pointer, and the chats give up the room.
  await drag(-100);
  await expect.poll(top).toBe(start - 100);
  expect(await height(chats)).toBe(shown - 100);

  // Down past where it began: more than ten chats show, and the bots scroll on their own.
  await drag(260);
  await expect.poll(top).toBe(start + 160);
  expect(await height(chats)).toBeGreaterThan(shown + 100);
  expect(await bots.locator(".cc-bot-scroll").evaluate(el => el.scrollHeight > el.clientHeight)).toBe(true);
  expect(await list.evaluate(el => el.scrollHeight <= el.clientHeight)).toBe(true);

  // Neither section can be dragged away.
  await drag(900);
  await expect(bots.getByRole("button", { name: "New bot" })).toBeInViewport();
  await drag(-900);
  await expect(list.locator(".cc-chat").first()).toBeInViewport();
  const kept = await top();

  await page.reload();
  await expect.poll(top).toBe(kept);
  await grip.focus();
  await page.keyboard.press("ArrowDown");
  await expect.poll(top).toBe(kept + 16);

  await grip.dblclick();
  await expect.poll(top).toBe(start);
});
