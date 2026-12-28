import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const HISTORY = [
  { role: "user", text: "Plan the trip", at: 1, images: [], model: "", thinking: "" },
  { role: "assistant", steps: [{ kind: "text", html: "<p>Here is a plan.</p>" }], replies: [], model: "" },
];

const now = Date.now();
/// Ten chats, the newest first by id: chat-0 changed a minute ago, chat-9 nine days ago. A pinned old one
/// and a chat live mode talked in are among them.
const SESSIONS = Array.from({ length: 10 }, (_, i) => ({
  id: `chat-${i}`,
  title: i === 1 ? "Spoken chat" : `Chat number ${i}`,
  pinned: i === 9,
  updated_at: now - (i === 0 ? 60_000 : i * 86_400_000),
}));

async function openBar(page: Page) {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: true, session: null }, list_sessions: SESSIONS, live_chats: ["chat-1"], open_session: HISTORY, session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#bar")).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("bar-shown", null));
}

const sentTo = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.session));
const windows = () => test.info().project.name === "Windows";
const commandKey = () => windows() ? "Control" : "Meta";
const command = (page: Page, key: string) => page.keyboard.press(`${commandKey()}+${key}`);

test("⌘2 goes on with the second chat in the bar, and the next prompt goes there", async ({ page }) => {
  await openBar(page);
  await expect(page.locator("#recent .dchat")).toHaveCount(9);
  await command(page, "2");
  await expect(page.locator("#body")).toContainText("Plan the trip");
  await expect(page.locator("#recent")).toHaveCount(0);
  await page.locator("#ask").fill("And the hotel?");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => sentTo(page)).toEqual(["chat-1"]);
});

test("a click on a row does the same, and words typed go along", async ({ page }) => {
  await openBar(page);
  await page.locator("#ask").fill("Draft a reply");
  await page.locator("#recent .dchat").nth(3).click();
  await expect(page.locator("#body")).toContainText("Plan the trip");
  await expect(page.locator("#ask")).toHaveValue("Draft a reply");
  await expect(page.locator("#ask")).toBeFocused();
  await page.locator("#ask").press("Enter");
  await expect.poll(() => sentTo(page)).toEqual(["chat-3"]);
});

test("holding the command key in a chat shows the numbered chats after three seconds", async ({ page }) => {
  await page.clock.install();
  await openBar(page);
  await command(page, "2");
  await expect(page.locator("#body")).toContainText("Plan the trip");
  await page.clock.pauseAt(Date.now() + 60_000);

  await page.keyboard.down(commandKey());
  await page.clock.runFor(2900);
  await expect(page.locator("#switcher")).toHaveCount(0);
  await page.clock.runFor(200);
  await expect(page.locator("#switcher .dchat")).toHaveCount(9);

  await page.keyboard.up(commandKey());
  await page.clock.runFor(100);
  await expect(page.locator("#switcher")).toHaveCount(0);
});
