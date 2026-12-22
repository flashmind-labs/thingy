import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const alert = (id: string, at: number) => ({ session_id: id, at, title: id, text: "Details", source: "assistant", read: false });

test("open alert preserves its reply draft while notifications update", async ({ page }) => {
  const opened = alert("alert", 5);
  await openDesktop(page, { alerts_list: [opened] });
  await page.getByRole("button", { name: /Notifications/ }).click();
  await page.locator('.nt-row[data-id="alert"]').click();
  const input = page.getByRole("textbox", { name: "Reply" });
  await input.fill("Keep this draft");
  await input.evaluate(el => { if (el instanceof HTMLInputElement) { el.setSelectionRange(2, 6); Reflect.set(window, "noticeReply", el); } });
  await page.evaluate(value => window.__navigation.emit("alerts", value), [alert("new", 8), opened]);
  expect(await input.evaluate(el => el === Reflect.get(window, "noticeReply") && document.activeElement === el && el instanceof HTMLInputElement && el.value === "Keep this draft" && el.selectionStart === 2 && el.selectionEnd === 6)).toBe(true);
  await page.keyboard.press("Escape");
  await expect(page.locator('.nt-row[data-id="alert"]')).toBeFocused();
});

test("waiting chat prompts appear in the bell, open the chat on click, and clear when resolved", async ({ page }) => {
  const chats = [
    { id: "chat-a", title: "Deploy check", pinned: false, updated_at: 2 },
    { id: "chat-b", title: "Notes", pinned: false, updated_at: 1 },
  ];
  await openDesktop(page, {
    alerts_list: [],
    list_sessions: chats,
    open_session: [],
    session_agents: [],
    session_files: [],
    session_sources: [],
  });
  await expect(page.locator(".cc-chat")).toHaveCount(2);

  await page.evaluate(() => window.__navigation.emit("chat-waiting", { id: "chat-a", title: "Input needed", reason: "input" }));
  await expect(page.locator(".nt-n")).toHaveText("1");
  await page.getByRole("button", { name: /Notifications/ }).click();
  const row = page.locator('.nt-row[data-id="chat-a"]');
  await expect(row).toContainText("Deploy check");
  await expect(row).toContainText("Input needed");

  await page.evaluate(() => window.__navigation.emit("approval-answered", { session: "chat-a", query_id: "q1" }));
  await expect(row).toHaveCount(0);

  await page.evaluate(() => window.__navigation.emit("chat-waiting", { id: "chat-b", title: "Allow Gmail: send email?", reason: "approval" }));
  await expect(page.locator('.nt-row[data-id="chat-b"]')).toContainText("Approval needed");
  await page.locator('.nt-row[data-id="chat-b"]').click();
  await expect(page.locator(".nt-pop")).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(c => c.command === "open_session" && c.args.id === "chat-b"))).toBe(true);
});
