import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const HISTORY = [
  { role: "user", text: "Plan the trip", at: 1, images: [], model: "", thinking: "" },
  { role: "assistant", steps: [{ kind: "text", html: "<p>Here is a plan.</p>" }], replies: [], model: "" },
];

const SESSIONS = [0, 1].map(i => ({ id: `chat-${i}`, title: `Chat number ${i}`, pinned: false, updated_at: Date.now() - i * 86_400_000, archived: false }));

test("marking the open chat unread leaves it and does not read it again", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: SESSIONS, open_session: HISTORY, unread_session: null, read_session: null, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-0" } }));
  await expect(page.locator("#body")).toContainText("Plan the trip");

  await page.locator("#side .cc-chat").first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "Mark as unread" }).click();

  const marks = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command.endsWith("read_session")).map(call => call.command));
  await expect.poll(marks).toEqual(["unread_session"]);
  await expect(page.locator("#body")).not.toContainText("Plan the trip");
  await page.waitForTimeout(300);
  expect(await marks()).toEqual(["unread_session"]);
});
