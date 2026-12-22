import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const SUBJECTS = ["Your order has shipped", "Booking confirmed", "Invoice for March", "Pickup reminder", "Return receipt", "Rate your trip", "Loyalty points update", "Updated terms"];

/// A card moving `count` emails, as the server sends it: the card's fields, then each email's.
function moveCard(count: number) {
  const emails = SUBJECTS.slice(0, count).flatMap((subject, i) => [
    { label: "Subject", value: subject, item: i + 1 },
    { label: "From", value: `Sample Sender ${i + 1} <sender${i + 1}@example.com>`, item: i + 1 },
  ]);
  return {
    role: "approval", query_id: `move-${count}`, app: "Fastmail", action: "update email",
    fields: [{ label: "Folder", value: "Inbox/Receipts", item: null }, { label: "Items", value: String(count), item: null }, ...emails],
  };
}

async function openCard(page: Page, count: number) {
  const user = { role: "user", text: "File these emails", at: 1, images: [], model: "", thinking: "" };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [user, moveCard(count)], session_agents: [], session_files: [], session_sources: [], list_apps: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const card = page.locator(".dcard");
  await expect(card).toContainText("update email?");
  return card;
}

test("an approval on eight emails shows them three at a time with a pager", async ({ page }) => {
  const errors = pageErrors(page);
  const card = await openCard(page, 8);
  await expect(card.locator(".kv").first()).toContainText("Inbox/Receipts");
  const rows = card.locator(".ditems li");
  await expect(rows).toHaveCount(3);
  await expect(rows.first().locator(".mn")).toHaveText(SUBJECTS[0] ?? "");
  await expect(rows.first().locator(".sc")).toHaveText("Sample Sender 1 <sender1@example.com>");
  const pager = card.locator(".dpager");
  await expect(pager).toContainText("1-3 of 8");
  const previous = pager.getByRole("button", { name: "Previous items" }), next = pager.getByRole("button", { name: "Next items" });
  await expect(previous).toBeDisabled();
  if (process.env.APPROVAL_ITEMS_SCREEN) await card.screenshot({ path: process.env.APPROVAL_ITEMS_SCREEN });

  await next.click();
  await expect(pager).toContainText("4-6 of 8");
  await expect(rows.first().locator(".mn")).toHaveText(SUBJECTS[3] ?? "");
  await next.click();
  await expect(pager).toContainText("7-8 of 8");
  await expect(rows).toHaveCount(2);
  await expect(next).toBeDisabled();
  await previous.click();
  await expect(pager).toContainText("4-6 of 8");
  // The buttons answer as before.
  await expect(card.getByRole("button", { name: /^Allow in this chat/ })).toBeVisible();
  expect(errors).toEqual([]);
});
