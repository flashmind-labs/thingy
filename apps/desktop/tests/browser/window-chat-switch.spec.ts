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

async function openChat(page: Page, session: string) {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: SESSIONS, open_session: HISTORY, session_agents: [], session_files: [], session_sources: [], center_palette_index: { chats: [], memories: [], routines: [] }, center_find_text: [] });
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

test("⇧⌘N opens a new window without leaving the chat, and sidebar context menu opens a chat in a new window", async ({ page }) => {
  await openChat(page, "chat-2");
  const newWindows = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "center_open_new_window").map(call => call.args.target));
  const targets = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "center_set_target").map(call => call.args.target));

  // Reporting the current chat for workspace restore on startup.
  await expect.poll(() => targets()).toContainEqual({ chat: { session: "chat-2" } });

  // Cmd+Shift+N opens a fresh window without hijacking the current chat.
  await page.keyboard.press(`${commandKey()}+Shift+N`);
  await expect.poll(() => newWindows()).toEqual([null]);
  await expect(page.locator("#side .cc-chat button[aria-current='true']")).toHaveAccessibleName("Chat number 2");

  // Sidebar chat context menu offers "Open in new window".
  await page.locator("#side .cc-chat", { hasText: "Chat number 1" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Open in new window" }).click();
  await expect.poll(() => newWindows()).toEqual([null, { chat: { session: "chat-1" } }]);
});
