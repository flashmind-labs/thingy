import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const HISTORY = [
  { role: "user", text: "Like that post", at: 1, images: [], model: "", thinking: "" },
  { role: "assistant", steps: [{ kind: "text", html: "<p>Liked it.</p>" }], replies: [], model: "" },
];

/// The bar's page, with Rust's current chat `session`: the one live mode last talked in.
async function openBar(page: Page, session: string | null) {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: true, session }, live_chats: [], open_session: HISTORY, session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#bar")).toBeVisible();
}

const sentTo = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.session));
const hideCalls = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "hide_bar").length);

test("a prompt typed in a bar opened with two taps starts a new chat, not the one live mode talked in", async ({ page }) => {
  await openBar(page, "chat-live");
  await page.evaluate(() => window.__navigation.emit("bar-shown", null));
  const ask = page.locator("#ask");
  await expect(ask).toBeVisible();
  await expect(page.locator("#body")).not.toContainText("Like that post");
  await ask.fill("https://example.com what is this?");
  await ask.press("Enter");
  await expect.poll(() => sentTo(page)).toHaveLength(1);
  expect((await sentTo(page))[0]).not.toBe("chat-live");
});

test("the bar shown again keeps an open chat, and Escape goes back to the new-chat view before hiding", async ({ page }) => {
  await openBar(page, "chat-picked");
  // A chat picked from the tray's Recent menu opens by name.
  await page.evaluate(() => window.__navigation.emit("bar-shown", "open"));
  await expect(page.locator("#body")).toContainText("Like that post");
  await expect(page.locator("#bar .dhints")).toContainText("back");

  // Reopening the bar with Option twice keeps that chat open, even with nothing typed.
  await page.evaluate(() => { window.__navigation.emit("bar-hidden", null); window.__navigation.emit("bar-shown", null); });
  await expect(page.locator("#body")).toContainText("Like that post");
  await expect(page.locator("#ask")).toBeFocused();
  await page.locator("#ask").fill("And the other one");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => sentTo(page)).toEqual(["chat-picked"]);

  // Escape in an open chat goes back to the new-chat view instead of hiding.
  await page.keyboard.press("Escape");
  await expect(page.locator("#body")).not.toContainText("Like that post");
  await expect(page.locator("#bar .dhints")).toContainText("to hide");
  expect(await hideCalls(page)).toBe(0);

  // Escape at the new-chat view hides the bar, and reopening leaves it on the new-chat view.
  await page.keyboard.press("Escape");
  await expect.poll(() => hideCalls(page)).toBe(1);
  await page.evaluate(() => { window.__navigation.emit("bar-hidden", null); window.__navigation.emit("bar-shown", null); });
  await expect(page.locator("#body")).not.toContainText("Like that post");
  await expect(page.locator("#ask")).toBeFocused();
});

test("the bar shown again keeps another view left open, such as the chat list", async ({ page }) => {
  await openBar(page, null);
  await page.evaluate(() => window.__navigation.emit("bar-shown", "chats"));
  await expect(page.locator("#find")).toBeVisible();
  await page.evaluate(() => { window.__navigation.emit("bar-hidden", null); window.__navigation.emit("bar-shown", null); });
  await expect(page.locator("#find")).toBeVisible();
  await expect(page.locator("#find")).toBeFocused();
});

test("the bar shown again stays on a reply still coming in a chat typed there", async ({ page }) => {
  await openBar(page, null);
  await page.evaluate(() => window.__navigation.hold("send_prompt"));
  await page.evaluate(() => window.__navigation.emit("bar-shown", null));
  await page.locator("#ask").fill("Summarise my week");
  await page.locator("#ask").press("Enter");
  await expect(page.locator("#body .turn")).toContainText("Summarise my week");
  await page.evaluate(() => { window.__navigation.emit("bar-hidden", null); window.__navigation.emit("bar-shown", null); });
  await expect(page.locator("#body .turn")).toContainText("Summarise my week");
});
