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
const label = (n: number) => `${windows() ? "Ctrl+" : "⌘"}${n}`;
const opened = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").map(call => call.args.id));

test("a new chat in the bar lists the nine latest chats, and the hint row names their keys", async ({ page }) => {
  await openBar(page);
  const rows = page.locator("#recent .dchat");
  await expect(rows).toHaveCount(9);
  await expect(rows.first()).toContainText(label(1));
  await expect(rows.first()).toContainText("Chat number 0");
  await expect(rows.nth(1)).toContainText("Spoken chat");
  await expect(rows.nth(1).locator(".vmic")).toHaveCount(1);
  await expect(rows.nth(8)).toContainText(label(9));
  // Recency alone: the pinned old chat is the tenth, left out.
  await expect(page.locator("#recent")).not.toContainText("Chat number 9");
  await expect(page.locator("#bar .dhints")).toContainText("recent");
  if (test.info().project.name === "macOS") await page.locator("#bar").screenshot({ path: "../../.dev/screens/bar-recent.png" });
});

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

test("a picked chat stays open when the bar is shown again, until Escape returns to the new-chat view", async ({ page }) => {
  await openBar(page);
  await command(page, "4");
  await expect(page.locator("#body")).toContainText("Plan the trip");
  await page.evaluate(() => { window.__navigation.emit("bar-hidden", null); window.__navigation.emit("bar-shown", null); });
  await expect(page.locator("#body")).toContainText("Plan the trip");
  await expect(page.locator("#recent")).toHaveCount(0);

  await page.keyboard.press("Escape");
  await expect(page.locator("#body")).not.toContainText("Plan the trip");
  await expect(page.locator("#recent .dchat")).toHaveCount(9);
  await page.evaluate(() => { window.__navigation.emit("bar-hidden", null); window.__navigation.emit("bar-shown", null); });
  await expect(page.locator("#body")).not.toContainText("Plan the trip");
  await expect(page.locator("#recent .dchat")).toHaveCount(9);
  await page.locator("#ask").fill("Something new");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => sentTo(page)).toHaveLength(1);
  expect((await sentTo(page))[0]).not.toBe("chat-3");
});

test("in a chat, ⌘1 to ⌘9 keep their numbers: ⌘1 and ⌘2 go back and forth, and the open chat's key does nothing", async ({ page }) => {
  await openBar(page);
  await command(page, "2");
  await expect(page.locator("#body")).toContainText("Plan the trip");
  await expect.poll(() => opened(page)).toEqual(["chat-1"]);
  await command(page, "1");
  await expect.poll(() => opened(page)).toEqual(["chat-1", "chat-0"]);
  await command(page, "2");
  await expect.poll(() => opened(page)).toEqual(["chat-1", "chat-0", "chat-1"]);
  await command(page, "2");
  await page.locator("#ask").fill("For the open chat");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => sentTo(page)).toEqual(["chat-1"]);
  expect(await opened(page)).toEqual(["chat-1", "chat-0", "chat-1"]);
});

test("words typed in a chat go along to the next one", async ({ page }) => {
  await openBar(page);
  await command(page, "3");
  await expect.poll(() => opened(page)).toEqual(["chat-2"]);
  await page.locator("#ask").fill("Half a thought");
  await command(page, "5");
  await expect.poll(() => opened(page)).toEqual(["chat-2", "chat-4"]);
  await expect(page.locator("#ask")).toHaveValue("Half a thought");
  await expect(page.locator("#ask")).toBeFocused();
});

test("holding ⌘ in a chat shows the numbered chats, the open one marked, until it is let go", async ({ page }) => {
  await openBar(page);
  await command(page, "2");
  await expect.poll(() => opened(page)).toEqual(["chat-1"]);
  await page.keyboard.down(commandKey());
  const strip = page.locator("#switcher");
  await expect(strip.locator(".dchat")).toHaveCount(9);
  await expect(strip.locator(".dchat").first()).toContainText(label(1));
  await expect(strip.locator('.dchat[aria-current="true"]')).toContainText("Spoken chat");
  if (test.info().project.name === "macOS") await page.locator("#bar").screenshot({ path: "../../.dev/screens/bar-switcher.png" });
  await page.keyboard.up(commandKey());
  await expect(strip).toHaveCount(0);

  // A key pressed with it, as for copying, keeps the strip away for that hold.
  await page.keyboard.down(commandKey());
  await page.keyboard.press("c");
  await page.waitForTimeout(400);
  await expect(strip).toHaveCount(0);
  await page.keyboard.up(commandKey());
});

test("the strip goes when a chat is picked, when the bar loses focus, and when a release went missing", async ({ page }) => {
  await openBar(page);
  await command(page, "2");
  await expect.poll(() => opened(page)).toEqual(["chat-1"]);
  const strip = page.locator("#switcher");

  await page.keyboard.down(commandKey());
  await expect(strip).toBeVisible();
  await page.keyboard.press("4");
  await expect(strip).toHaveCount(0);
  await expect.poll(() => opened(page)).toEqual(["chat-1", "chat-3"]);
  await page.keyboard.up(commandKey());

  await page.keyboard.down(commandKey());
  await expect(strip).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await expect(strip).toHaveCount(0);
  await page.keyboard.up(commandKey());

  // The key let go while the window was away: the next key without it ends the strip.
  await page.keyboard.down(commandKey());
  await expect(strip).toBeVisible();
  await page.evaluate(() => document.dispatchEvent(new KeyboardEvent("keydown", { key: "a", bubbles: true })));
  await expect(strip).toHaveCount(0);
  await page.keyboard.up(commandKey());

  // A click on a row goes there too. Ctrl+click is no click on Windows, so there only the keys do.
  if (windows()) return;
  await page.keyboard.down(commandKey());
  await strip.locator(".dchat").nth(5).click();
  await expect.poll(() => opened(page)).toEqual(["chat-1", "chat-3", "chat-5"]);
  await expect(strip).toHaveCount(0);
  await page.keyboard.up(commandKey());
});
