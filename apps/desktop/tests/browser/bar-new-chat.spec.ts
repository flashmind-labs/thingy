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

test("the bar shown again starts a new chat unless words are left unsent", async ({ page }) => {
  await openBar(page, "chat-picked");
  // A chat picked from the tray's Recent menu opens by name.
  await page.evaluate(() => window.__navigation.emit("bar-shown", "open"));
  await expect(page.locator("#body")).toContainText("Like that post");

  await page.evaluate(() => { window.__navigation.emit("bar-hidden", null); window.__navigation.emit("bar-shown", null); });
  await expect(page.locator("#body")).not.toContainText("Like that post");

  await page.evaluate(() => window.__navigation.emit("bar-shown", "open"));
  await expect(page.locator("#body")).toContainText("Like that post");
  await page.locator("#ask").fill("And the other one");
  await page.evaluate(() => { window.__navigation.emit("bar-hidden", null); window.__navigation.emit("bar-shown", null); });
  await expect(page.locator("#body")).toContainText("Like that post");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => sentTo(page)).toEqual(["chat-picked"]);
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
