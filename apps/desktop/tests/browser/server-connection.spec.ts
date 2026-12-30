import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("a disconnect shows a bar over a window that stays usable, and recovery preserves the chat draft", { tag: "@webkit" }, async ({ page }) => {
  await openDesktop(page);
  const draft = page.locator("#ask");
  await draft.fill("Keep these words");
  await page.evaluate(() => window.__navigation.emit("server-reconnecting", true));
  const banner = page.locator(".server-reconnect");
  await expect(banner.getByRole("alert")).toContainText("Disconnected");
  expect(await banner.evaluate(node => {
    const rect = node.getBoundingClientRect();
    return rect.top === 0 && rect.width === innerWidth && getComputedStyle(node, "::after").content === "none";
  })).toBe(true);
  await banner.getByRole("button", { name: "Retry now" }).click();
  expect(await page.evaluate(() => window.__navigation.calls().filter(call =>
    call.command === "server_connection" && call.args.retry))).toHaveLength(1);
  await page.evaluate(() => {
    window.__navigation.emit("server-reconnecting", false);
    window.__navigation.emit("reconnected", null);
  });
  await expect(banner).toHaveCount(0);
  await expect(draft).toHaveValue("Keep these words");
});

test("messages sent while disconnected wait and go out on reconnecting", async ({ page }) => {
  await openDesktop(page, { steer_run: "taken" });
  await page.evaluate(() => {
    window.__navigation.hold("send_prompt");
    window.__navigation.emit("server-reconnecting", true);
  });
  const ask = page.locator("#ask");
  await ask.fill("First");
  await page.locator("#sendAsk").click();
  await expect(page.getByText("Not sent yet, goes out once reconnected")).toBeVisible();
  await ask.fill("Second");
  await ask.press("Enter");
  await expect(page.locator("#queue")).toContainText("once reconnected");

  // The native side holds the first prompt and sends it itself; its run then starts.
  await page.evaluate(() => {
    const sent = window.__navigation.calls().find(call => call.command === "send_prompt");
    const channel = sent?.args.onEvent as { onmessage(event: unknown): void };
    channel.onmessage({ kind: "started", run_id: "run-1", session_id: sent?.args.session });
  });
  await expect(page.getByText("Not sent yet")).toHaveCount(0);
  const steers = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "steer_run").map(call => call.args.message));
  expect(await steers()).toEqual([]);

  await page.evaluate(() => {
    window.__navigation.emit("server-reconnecting", false);
    window.__navigation.emit("reconnected", null);
  });
  await expect.poll(steers).toEqual(["Second"]);
  await expect(page.locator("#queue")).toHaveCount(0);
});

test("first download shows percent in the sidebar, pauses on disconnect, and confirms completion", { tag: "@webkit" }, async ({ page }) => {
  await openDesktop(page, {
    list_sessions: [{ id: "chat-1", title: "Saved chat", pinned: false, updated_at: 1000, bot_id: null, archived: false, unread: false }],
  });

  await page.evaluate(() => window.__navigation.emit("chat-sync-status", { kind: "downloading", percent: 38 }));
  const row = page.locator("#side .sy-row");
  await expect(row).toBeVisible();
  await expect(row).toContainText("Downloading chats");
  await expect(row).toContainText("38%");
  await expect(page.locator(".cc-top .sy-pill")).toBeHidden();

  await page.evaluate(() => window.__navigation.emit("server-reconnecting", true));
  await expect(page.locator(".server-reconnect")).toBeVisible();
  await expect(row).toContainText("Paused at 38%");

  await page.evaluate(() => {
    window.__navigation.emit("server-reconnecting", false);
    window.__navigation.emit("chat-sync-status", { kind: "downloading", percent: 72 });
  });
  await expect(row).toContainText("Downloading chats");
  await expect(row).toContainText("72%");

  await page.evaluate(() => window.__navigation.emit("chat-sync-status", { kind: "idle" }));
  await expect(row).toContainText("Up to date");
  await expect(row).toHaveCount(0);
});

test("quick catch-up stays silent, while a slow sync shows in the sidebar, open chat, and mobile top bar", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 780 });
  await openDesktop(page, {
    list_sessions: [{ id: "chat-1", title: "Saved chat", pinned: false, updated_at: 1000, bot_id: null, archived: false, unread: false }],
    open_session: [
      { role: "user", text: "Hello", at: 1000, images: [], model: "", thinking: "" },
      { role: "assistant", steps: [{ kind: "text", html: "<p>Hi there</p>" }], replies: [], model: "" },
    ],
  });

  // Quick sync (< 1 s) shows nothing and no "Up to date" flash.
  await page.evaluate(() => {
    window.__navigation.emit("chat-sync-status", { kind: "syncing" });
    window.__navigation.emit("chat-sync-status", { kind: "idle" });
  });
  await expect(page.locator(".sy-row")).toHaveCount(0);
  await expect(page.locator(".sy-pill")).toHaveCount(0);

  // Slow sync (> 1 s) shows a full pill on home.
  await page.evaluate(() => window.__navigation.emit("chat-sync-status", { kind: "syncing" }));
  const pill = page.locator(".cc-top .sy-pill");
  await expect(pill).toBeVisible();
  await expect(pill).toContainText("Syncing chats");

  // In an open chat, the pill becomes compact and the chat shows a placeholder tail.
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-1" } }));
  await expect(page.locator(".cc-top .sy-pill.icon.beside")).toBeVisible();
  await expect(page.locator(".sy-new")).toContainText("Getting new messages");

  await page.evaluate(() => window.__navigation.emit("chat-sync-status", { kind: "idle" }));
  await expect(page.locator(".sy-new")).toHaveCount(0);
  await expect(page.locator("#side .sy-row")).toContainText("Up to date");
});
