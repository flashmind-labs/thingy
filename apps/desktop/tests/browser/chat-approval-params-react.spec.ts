import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const LABELS = Array.from({ length: 8 }, (_, i) => `Label ${i + 1}`);

/// A card for sending an email, with every argument as the server sends it: secrets masked.
const ARGUMENTS = JSON.stringify({
  api_key: "••••••",
  body: "Hi Sam,\n\nThe plans for Saturday are attached. A long line that wraps instead of running off the card.",
  options: { draft: false, retries: 3, reply_to: null, headers: { "X-Sample": "yes" } },
  labels: LABELS,
  to: [{ name: "Sam Sample", email: "sam@example.com" }],
});

async function openCard(page: Page, args: string) {
  const user = { role: "user", text: "Send the plans", at: 1, images: [], model: "", thinking: "" };
  const card = {
    role: "approval", query_id: "send-1", app: "Gmail", action: "send email",
    fields: [{ label: "To", value: "sam@example.com", item: null, email: null }],
    arguments: args,
  };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [user, card], session_agents: [], session_files: [], session_sources: [], list_apps: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const shown = page.locator(".dcard");
  await expect(shown).toContainText("send email?");
  return shown;
}

test("an approval lists every parameter, folded until opened", async ({ page }) => {
  const errors = pageErrors(page);
  const card = await openCard(page, ARGUMENTS);
  // The plain card stays on top as before.
  await expect(card.locator(".kv").first()).toContainText("sam@example.com");

  const params = card.locator("details.dparams");
  await expect(params).toHaveCount(1);
  await expect(params).not.toHaveAttribute("open", "");
  await expect(params.locator(".k").first()).toBeHidden();

  await params.locator("summary").first().click();
  await expect(params).toHaveAttribute("open", "");
  const rows = params.locator(":scope > ul > li");
  await expect(rows).toHaveCount(5);
  await expect(rows.nth(0)).toContainText("api_key:");
  // A secret shows as hidden, never as its value.
  await expect(rows.nth(0).locator(".masked")).toHaveText("hidden");
  await expect(rows.nth(1)).toContainText("The plans for Saturday are attached.");

  // Nested objects sit under their key, indented, nested again where they nest.
  const options = rows.nth(2);
  await expect(options.locator(":scope > ul > li")).toHaveCount(4);
  await expect(options).toContainText("draft: false");
  await expect(options).toContainText("reply_to: null");
  await expect(options).toContainText("X-Sample: yes");

  // A long list starts folded with its length.
  const labels = rows.nth(3).locator("details");
  await expect(labels.locator("summary")).toHaveText("labels: 8 items");
  await expect(labels).not.toHaveAttribute("open", "");
  await labels.locator("summary").click();
  await expect(labels.locator("li")).toHaveCount(8);
  await expect(labels.locator("li").nth(7)).toHaveText("8: Label 8");

  // A short list is open, its items numbered.
  await expect(rows.nth(4)).toContainText("1:");
  await expect(rows.nth(4)).toContainText("email: sam@example.com");
  if (process.env.APPROVAL_PARAMS_SCREEN) await card.screenshot({ path: process.env.APPROVAL_PARAMS_SCREEN });
  expect(errors).toEqual([]);
});

test("a card over several calls lists each call", async ({ page }) => {
  const card = await openCard(page, JSON.stringify([{ to: "a@example.com" }, { to: "b@example.com", token: "••••••" }]));
  const params = card.locator("details.dparams");
  await params.locator("summary").first().click();
  const rows = params.locator(":scope > ul > li");
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(0)).toContainText("Call 1:");
  await expect(rows.nth(1)).toContainText("to: b@example.com");
  await expect(rows.nth(1).locator(".masked")).toHaveText("hidden");
});

test("a card from a server before parameters shows no section", async ({ page }) => {
  const card = await openCard(page, "");
  await expect(card.locator("details.dparams")).toHaveCount(0);
});
