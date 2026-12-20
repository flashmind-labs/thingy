import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("a disconnect dims the whole window and recovery preserves the chat draft", async ({ page }) => {
  await openDesktop(page);
  const draft = page.locator("#ask");
  await draft.fill("Keep these words");
  await page.evaluate(() => window.__navigation.emit("server-reconnecting", true));
  const banner = page.locator(".server-reconnect");
  await expect(banner.getByRole("alert")).toContainText("Disconnected");
  expect(await banner.evaluate(node => {
    const rect = node.getBoundingClientRect();
    const shade = getComputedStyle(node, "::after");
    return rect.top === 0 && rect.width === innerWidth && shade.backdropFilter.includes("grayscale")
      && parseFloat(shade.top) === rect.height && parseFloat(shade.height) === innerHeight - rect.height;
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

test("windows opened offline show retries immediately, including the quick bar", async ({ page }) => {
  await page.setViewportSize({ width: 460, height: 520 });
  await openDesktop(page, { server_connection: true });
  const retry = page.getByRole("button", { name: "Retry now" });
  await expect(retry).toBeInViewport();
  await page.goto("https://app.test/index.html");
  await expect(retry).toBeInViewport();
  await page.evaluate(() => window.__navigation.emit("server-reconnecting", false));
  await expect(retry).toHaveCount(0);
});

test("retry remains visible above settings and clears without a page reload", async ({ page }) => {
  await openDesktop(page);
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await expect(sheet).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("server-reconnecting", true));
  const retry = page.getByRole("button", { name: "Retry now" });
  await retry.click();
  await page.evaluate(() => window.__navigation.emit("server-reconnecting", false));
  await expect(retry).toHaveCount(0);
  await expect(sheet).toBeVisible();
});
