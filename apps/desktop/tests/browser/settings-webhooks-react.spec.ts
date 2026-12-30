import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const at = Date.UTC(2026, 11, 3, 12);
const deploy = { id: "w1", name: "Deploys", url: "https://hooks.example.com/webhooks/t1", custom_domain: null, has_secret: true, prompt: "Tell me about failures", chat_id: null, bot_id: null, enabled: true, last_triggered_at: null, created_at: at, updated_at: at };
const billing = { ...deploy, id: "w2", name: "Billing", url: "https://hooks.example.com/webhooks/t2", prompt: null };
const base = { status: linked, settings, list_devices: { devices: [], server: "answered" }, list_webhooks: { public_url: "https://hooks.example.com", http_listen: "127.0.0.1:8080", webhooks: [deploy] } };

async function openWebhooks(page: Page) {
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Webhooks/ }).click();
  return sheet;
}

const accepted = { id: 60, at, address: "203.0.113.7", agent: "TwilioProxy/1.1", event: "message.received", outcome: "accepted", payload: '{"type":"message.received","body":"hello"}' };
const refused = { id: 11, at: at - 60_000, address: null, agent: null, event: null, outcome: "bad_signature", payload: null };

const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(c => c.command === name).map(c => c.args), command);

test("a webhook is added with a generated secret, shown once", async ({ page }) => {
  await openDesktop(page, { ...base, create_webhook: { webhook: billing, generated_secret: "fake-generated" } });
  const sheet = await openWebhooks(page);
  await sheet.getByRole("button", { name: "Add a webhook" }).click();
  const form = sheet.getByRole("form", { name: "Add a webhook" });
  await form.getByRole("button", { name: "Add webhook" }).click();
  await expect(form.getByRole("alert")).toHaveText("Enter a name.");

  await form.getByLabel("Name").fill("Billing");
  await form.getByRole("radio", { name: "Paste" }).click();
  await form.getByRole("button", { name: "Add webhook" }).click();
  await expect(form.getByRole("alert")).toContainText("Paste the secret");
  expect(await calls(page, "create_webhook")).toEqual([]);

  await form.getByRole("radio", { name: "Generate" }).click();
  await form.getByLabel("Custom domain").fill("https://hooks.example.org/");
  await form.getByRole("button", { name: "Add webhook" }).click();
  await expect(form).toHaveCount(0);
  await expect(sheet.getByRole("group", { name: "Billing" })).toContainText(billing.url);
  expect(await calls(page, "create_webhook")).toEqual([{ name: "Billing", customDomain: "https://hooks.example.org", secret: null, generateSecret: true, prompt: null, botId: null }]);

  const secret = sheet.getByRole("status").filter({ hasText: "Signing secret for Billing" });
  await expect(secret).toContainText("fake-generated");
  await secret.getByRole("button", { name: "Dismiss" }).click();
  await expect(sheet.getByText("fake-generated")).toHaveCount(0);
});

test("a webhook shows who called it, a page at a time", async ({ page }) => {
  await openDesktop(page, { ...base, list_webhook_calls: { calls: [accepted], more: true } });
  const sheet = await openWebhooks(page);
  const row = sheet.getByRole("group", { name: "Deploys" });
  await row.getByRole("button", { name: "Show calls" }).click();

  const log = row.getByRole("list", { name: "Calls in the last 7 days" }).getByRole("listitem");
  await expect(log).toHaveCount(1);
  await expect(log).toContainText("203.0.113.7");
  await expect(log).toContainText("message.received · TwilioProxy/1.1");
  await expect(log).toContainText("Accepted");
  await log.first().getByRole("button").click();
  await expect(log.first()).toContainText('"body": "hello"');

  await page.evaluate(value => window.__navigation.respond("list_webhook_calls", value), { calls: [refused], more: false });
  await row.getByRole("button", { name: "Show older" }).click();
  await expect(log).toHaveCount(2);
  await expect(log.nth(1)).toContainText("Unknown address");
  await expect(log.nth(1)).toContainText("Refused: wrong signature");
  await expect(row.getByRole("button", { name: "Show older" })).toHaveCount(0);
  expect(await calls(page, "list_webhook_calls")).toEqual([{ id: "w1", before: null }, { id: "w1", before: 60 }]);

  await row.getByRole("button", { name: "Hide calls" }).click();
  await page.evaluate(() => window.__navigation.respond("list_webhook_calls", null));
  await row.getByRole("button", { name: "Show calls" }).click();
  await expect(row).toContainText("Update the server to see the calls.");
});
