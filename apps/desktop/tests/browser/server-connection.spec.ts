import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("a disconnect shows a bar over a window that stays usable, and recovery preserves the chat draft", async ({ page }) => {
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

test("a window opened offline shows retries, and the quick bar only makes messages wait", async ({ page }) => {
  await page.setViewportSize({ width: 460, height: 520 });
  await openDesktop(page, { server_connection: true });
  const retry = page.getByRole("button", { name: "Retry now" });
  await expect(retry).toBeInViewport();
  await page.evaluate(() => window.__navigation.emit("server-reconnecting", false));
  await expect(retry).toHaveCount(0);

  await page.clock.install({ time: 0 });
  await page.goto("https://app.test/index.html");
  const ask = page.locator("#ask");
  await expect(ask).toBeVisible();
  await page.evaluate(() => window.__navigation.hold("send_prompt"));
  await page.clock.runFor(3000);
  await expect(page.locator(".server-reconnect")).toHaveCount(0);
  await ask.fill("First");
  await ask.press("Enter");
  await expect(page.getByText("Not sent yet, goes out once reconnected")).toBeVisible();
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

test("a loss shorter than two seconds shows no bar", async ({ page }) => {
  await page.clock.install({ time: 0 });
  await openDesktop(page);
  await page.clock.pauseAt(60_000);
  const banner = page.locator(".server-reconnect");
  const lost = (value: boolean) => page.evaluate(value => window.__navigation.emit("server-reconnecting", value), value);

  await lost(true);
  await page.clock.runFor(1900);
  await expect(banner).toHaveCount(0);
  await lost(false);
  await page.clock.runFor(5000);
  await expect(banner).toHaveCount(0);

  await lost(true);
  await page.clock.runFor(1900);
  await expect(banner).toHaveCount(0);
  await page.clock.runFor(200);
  await expect(banner).toBeVisible();
});
