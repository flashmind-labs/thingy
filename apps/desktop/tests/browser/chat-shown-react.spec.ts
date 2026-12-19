import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const EMAIL = {
  subject: "Your invoice", from: "Ada <ada@example.com>", to: "me@example.com", cc: "", date: "2026-12-18T08:30:00Z",
  body: { kind: "text", text: "Attached is the invoice for December." },
  attachments: [],
};

const CARD = {
  emails: [
    { email: { app: "gmail", id: "18c1", account: null }, from: "Ada <ada@example.com>", subject: "Your invoice", date: "2026-12-18T08:30:00Z", snippet: "Attached is the invoice for December." },
    { email: { app: "gmail", id: "18c2", account: null }, from: "Bob <bob@example.com>", subject: "Lunch on Friday", date: null, snippet: "" },
  ],
  files: [{ id: "f1", name: "invoice.pdf", mime: "application/pdf", size: 8 }],
};

test("a shown email card from history opens the email in the reader", async ({ page }) => {
  const errors = pageErrors(page);
  const user = { role: "user", text: "Show me the invoice emails", at: 1, images: [], model: "", thinking: "" };
  const show = { kind: "tool", name: "show", label: "Showing", success: true, route: null, shown: "call-show-1", file: null, images: [], products: null, cards: null, chart: null, agent: null, output: "Shown: 2 emails and 1 file.", arguments: null };
  const assistant = { role: "assistant", steps: [show, { kind: "text", html: "<p>Here they are.</p>" }], replies: [], model: "" };
  await openDesktop(page, { open_session: [user, assistant], session_agents: [], session_files: [], session_sources: [], list_apps: [], shown_card: CARD, read_email: EMAIL });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const card = page.locator(".dshown");
  await expect(card.locator("button.dopen")).toHaveCount(2);
  await expect(card).toContainText("Lunch on Friday");
  await expect(page.locator(".dfile")).toContainText("invoice.pdf");
  expect(await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "shown_card").map(call => call.args))).toEqual([{ callId: "call-show-1" }]);

  await card.getByRole("button", { name: "Open Your invoice" }).click();
  const reader = page.locator(".dreader");
  await expect(reader).toContainText("Attached is the invoice for December.");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "read_email").map(call => call.args))).toEqual([{ email: { app: "gmail", id: "18c1", account: null } }]);

  await page.keyboard.press("Escape");
  await expect(reader).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("a card of hundreds of emails draws the first ten until Show all", async ({ page }) => {
  const errors = pageErrors(page);
  const emails = Array.from({ length: 300 }, (_, i) => ({ email: { app: "fastmail", id: `m${i}`, account: null }, from: "Ada <ada@example.com>", subject: `Receipt ${i + 1}`, date: null, snippet: "" }));
  const user = { role: "user", text: "Show all my receipts", at: 1, images: [], model: "", thinking: "" };
  const show = { kind: "tool", name: "show", label: "Showing", success: true, route: null, shown: "call-show-2", file: null, images: [], products: null, cards: null, chart: null, agent: null, output: "Shown: 300 emails.", arguments: null };
  const assistant = { role: "assistant", steps: [show], replies: [], model: "" };
  await openDesktop(page, { open_session: [user, assistant], session_agents: [], session_files: [], session_sources: [], list_apps: [], shown_card: { emails, files: [] } });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const card = page.locator(".dshown");
  await expect(card.locator("button.dopen")).toHaveCount(10);
  // At the end of the chat, the rows already read stay where they were.
  const tenth = card.locator("button.dopen").nth(9);
  await expect.poll(() => page.locator("#body").evaluate(body => body.scrollHeight - body.scrollTop - body.clientHeight)).toBeLessThan(2);
  await page.evaluate(() => new Promise<void>(resolve => setTimeout(() => requestAnimationFrame(() => resolve()), 400)));
  const before = (await tenth.boundingBox())?.y;
  const button = card.getByRole("button", { name: "Show all 300 emails" });
  const box = await button.boundingBox();
  if (!box) throw new Error("not on screen");
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await expect(card.locator("button.dopen")).toHaveCount(300);
  await page.evaluate(() => new Promise<void>(resolve => setTimeout(() => requestAnimationFrame(() => resolve()), 700)));
  expect((await tenth.boundingBox())?.y).toBe(before);
  await expect(card).toContainText("Receipt 300");
  await expect(card.getByRole("button", { name: /Show all/ })).toHaveCount(0);
  expect(errors).toEqual([]);
});
