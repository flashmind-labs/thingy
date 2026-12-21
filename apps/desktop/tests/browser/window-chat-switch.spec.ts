import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const HISTORY = [
  { role: "user", text: "Plan the trip", at: 1, images: [], model: "", thinking: "" },
  { role: "assistant", steps: [{ kind: "text", html: "<p>Here is a plan.</p>" }], replies: [], model: "" },
];

const now = Date.now();
/// Ten chats, chat-0 the newest; chat-9 is pinned and the oldest.
const SESSIONS = Array.from({ length: 10 }, (_, i) => ({
  id: `chat-${i}`,
  title: `Chat number ${i}`,
  pinned: i === 9,
  updated_at: now - (i === 0 ? 60_000 : i * 86_400_000),
}));

const windows = () => test.info().project.name === "Windows";
const commandKey = () => windows() ? "Control" : "Meta";
const command = (page: Page, key: string) => page.keyboard.press(`${commandKey()}+${key}`);
const opened = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").map(call => call.args.id));
const sentTo = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.session));

async function openChat(page: Page, session: string) {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: SESSIONS, open_session: HISTORY, session_agents: [], session_files: [], session_sources: [], center_palette_index: { actions: [], settings: [], chats: [], memories: [], routines: [] }, center_find_text: [] });
  await expect(page.locator("#side .cc-chat").first()).toBeVisible();
  await page.evaluate(id => window.__navigation.open({ chat: { session: id } }), session);
  await expect(page.locator("#body")).toContainText("Plan the trip");
  await expect.poll(() => opened(page)).toEqual([session]);
}

test("⌘1 to ⌘9 in the window's chat go to the latest chats, and Back returns", async ({ page }) => {
  await openChat(page, "chat-2");
  await command(page, "1");
  await expect.poll(() => opened(page)).toEqual(["chat-2", "chat-0"]);
  await expect(page.locator("#side .cc-chat button[aria-current='true']")).toHaveAccessibleName("Chat number 0");
  await command(page, "3");
  await expect.poll(() => opened(page)).toEqual(["chat-2", "chat-0", "chat-2"]);
  // The open chat's own key stays put.
  await command(page, "3");
  await page.waitForTimeout(100);
  expect(await opened(page)).toEqual(["chat-2", "chat-0", "chat-2"]);
  // Each jump is a visit, as a click in the sidebar is.
  await command(page, "[");
  await expect.poll(() => opened(page)).toEqual(["chat-2", "chat-0", "chat-2", "chat-0"]);
  await expect(page.locator("#side .cc-chat button[aria-current='true']")).toHaveAccessibleName("Chat number 0");
});

test("words typed in the window's chat go along to the next one", async ({ page }) => {
  await openChat(page, "chat-2");
  await page.locator("#ask").fill("Half a thought");
  await command(page, "5");
  await expect.poll(() => opened(page)).toEqual(["chat-2", "chat-4"]);
  await expect(page.locator("#ask")).toHaveValue("Half a thought");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => sentTo(page)).toEqual(["chat-4"]);
});

test("holding ⌘ in the window's chat shows the numbered chats until it is let go", async ({ page }) => {
  await openChat(page, "chat-1");
  const strip = page.locator("#switcher");
  await page.keyboard.down(commandKey());
  await expect(strip.locator(".dchat")).toHaveCount(9);
  await expect(strip.locator(".dchat").first()).toContainText(`${windows() ? "Ctrl+" : "⌘"}1`);
  await expect(strip.locator('.dchat[aria-current="true"]')).toContainText("Chat number 1");
  if (test.info().project.name === "macOS") { await strip.evaluate(el => Promise.all(el.getAnimations().map(a => a.finished))); await page.screenshot({ path: "../../.dev/screens/window-switcher.png" }); }
  await page.keyboard.up(commandKey());
  await expect(strip).toHaveCount(0);

  await page.keyboard.down(commandKey());
  await expect(strip).toBeVisible();
  await page.keyboard.press("2");
  await expect(strip).toHaveCount(0);
  await page.keyboard.up(commandKey());
  // ⌘2 is the open chat: nothing new opens.
  expect(await opened(page)).toEqual(["chat-1"]);

  await page.keyboard.down(commandKey());
  await expect(strip).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await expect(strip).toHaveCount(0);
  await page.keyboard.up(commandKey());
});

test("with the search palette open, ⌘1 to ⌘9 leave the chat behind it alone", async ({ page }) => {
  await openChat(page, "chat-1");
  await page.getByRole("button", { name: /^Search/ }).click();
  await expect(page.getByRole("dialog", { name: "Search" })).toBeVisible();
  await command(page, "3");
  await page.keyboard.down(commandKey());
  await page.waitForTimeout(400);
  await expect(page.locator("#switcher")).toHaveCount(0);
  await page.keyboard.up(commandKey());
  expect(await opened(page)).toEqual(["chat-1"]);
});

test("Ctrl+Tab in the window's prompt goes to the next chat in the sidebar, wraps, and Ctrl+Shift+Tab goes back", async ({ page }) => {
  // The sidebar lists the pinned chat-9 first, then chat-0 to chat-4.
  await openChat(page, "chat-4");
  const ask = page.locator("#ask");
  await ask.focus();
  await page.keyboard.press("Control+Tab");
  await expect.poll(() => opened(page)).toEqual(["chat-4", "chat-9"]);
  await expect(page.locator("#side .cc-chat button[aria-current='true']")).toHaveAccessibleName("Chat number 9");
  // The prompt keeps the focus, as after a click in the sidebar.
  await expect(ask).toBeFocused();
  await page.keyboard.press("Control+Tab");
  await expect.poll(() => opened(page)).toEqual(["chat-4", "chat-9", "chat-0"]);
  await expect(ask).toBeFocused();
  await page.keyboard.press("Control+Shift+Tab");
  await expect.poll(() => opened(page)).toEqual(["chat-4", "chat-9", "chat-0", "chat-9"]);
  // Shift+Tab alone moves focus as always and opens nothing.
  await page.keyboard.press("Shift+Tab");
  await page.waitForTimeout(200);
  expect(await opened(page)).toEqual(["chat-4", "chat-9", "chat-0", "chat-9"]);
});

test("mouse side buttons go back and forward, and stay quiet behind dialogs", async ({ page }) => {
  const side = (button: number) => page.evaluate(button =>
    (["mousedown", "mouseup"] as const).map(type => {
      const event = new MouseEvent(type, { button, bubbles: true, cancelable: true });
      document.body.dispatchEvent(event);
      return event.defaultPrevented;
    }), button);

  await openChat(page, "chat-2");
  await command(page, "1");
  await expect.poll(() => opened(page)).toEqual(["chat-2", "chat-0"]);

  expect(await side(3)).toEqual([true, true]);
  await expect.poll(() => opened(page)).toEqual(["chat-2", "chat-0", "chat-2"]);
  await expect(page.locator("#side .cc-chat button[aria-current='true']")).toHaveAccessibleName("Chat number 2");

  expect(await side(4)).toEqual([true, true]);
  await expect.poll(() => opened(page)).toEqual(["chat-2", "chat-0", "chat-2", "chat-0"]);
  await expect(page.locator("#side .cc-chat button[aria-current='true']")).toHaveAccessibleName("Chat number 0");

  await page.getByRole("button", { name: /^Search/ }).click();
  await expect(page.getByRole("dialog", { name: "Search" })).toBeVisible();
  expect(await side(3)).toEqual([true, true]);
  await page.waitForTimeout(100);
  expect(await opened(page)).toEqual(["chat-2", "chat-0", "chat-2", "chat-0"]);
});

test("the sidebar's chat menu has no Open in window", async ({ page }) => {
  await openChat(page, "chat-2");
  await page.locator("#side .cc-chat").first().click({ button: "right" });
  await expect(page.getByText("Rename…")).toBeVisible();
  await expect(page.getByText("Open in window")).toHaveCount(0);
});
