import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const HISTORY = [
  { role: "user", text: "Plan the trip", at: 1, images: [], model: "", thinking: "" },
  { role: "assistant", steps: [{ kind: "text", html: "<p>Here is a plan.</p>" }], replies: [], model: "" },
];

const now = Date.now();
const SESSIONS = [0, 1, 2].map(i => ({ id: `chat-${i}`, title: `Chat number ${i}`, pinned: false, updated_at: now - i * 86_400_000, archived: i === 2 }));

const archiveKey = () => `${test.info().project.name === "Windows" ? "Control" : "Meta"}+Shift+W`;
const archived = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "archive_session").map(call => call.args));
const rows = (page: Page) => page.locator("#side .cc-chat .tt");

async function openChat(page: Page) {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: SESSIONS, open_session: HISTORY, archive_session: null, session_agents: [], session_files: [], session_sources: [] });
  await expect(rows(page)).toHaveText(["Chat number 0", "Chat number 1"]);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-0" } }));
  await expect(page.locator("#body")).toContainText("Plan the trip");
}

test("the shortcut archives the open chat and moves to the next one", async ({ page }) => {
  await openChat(page);
  await page.keyboard.press(archiveKey());
  await expect.poll(() => archived(page)).toEqual([{ id: "chat-0", archived: true }]);
  await expect(page.locator("#side .cc-chat button[aria-current='true']")).toHaveAccessibleName("Chat number 1");
});

test("the sidebar row archives its chat without opening it", async ({ page }) => {
  await openChat(page);
  const row = page.locator("#side .cc-chat").nth(1);
  await row.hover();
  await row.getByRole("button", { name: "Archive" }).click();
  await expect.poll(() => archived(page)).toEqual([{ id: "chat-1", archived: true }]);
  await expect(page.locator("#side .cc-chat button[aria-current='true']")).toHaveAccessibleName("Chat number 0");
});

test("an older server's refusal is shown and the chat stays open", async ({ page }) => {
  await openChat(page);
  await page.evaluate(() => window.__navigation.rejectWith("archive_session", "Update your Thingy server to archive chats."));
  await page.keyboard.press(archiveKey());
  await expect(page.getByRole("dialog")).toContainText("Update your Thingy server to archive chats.");
  await expect(page.locator("#side .cc-chat button[aria-current='true']")).toHaveAccessibleName("Chat number 0");
});
