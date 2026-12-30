import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const at = Date.UTC(2026, 11, 3, 12);
const secret = (name: string, hosts: string[], unreadable = false, always: string[] = []) => ({ name, hosts, created_at: at, updated_at: at, unreadable, always });
const base = { status: linked, settings, list_devices: { devices: [], server: "answered" }, list_secrets: [secret("EXAMPLE_TOKEN", ["api.example.com", "*.example.com"], false, ["api.example.com"]), secret("OLD_TOKEN", ["old.example.com"], true)] };

async function openSecrets(page: Page) {
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Secrets/ }).click();
  return sheet;
}

const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(c => c.command === name).map(c => c.args), command);

test("adding checks the name first, then sends the secret and clears the value", async ({ page }) => {
  await openDesktop(page, { ...base, add_secret: secret("NEW_TOKEN", ["api.example.com"]) });
  const sheet = await openSecrets(page);
  await sheet.getByRole("button", { name: "Add a secret" }).click();
  const form = sheet.getByRole("form", { name: "Add a secret" });
  await form.getByLabel("Name").fill("new-token");
  await form.getByLabel("Value").fill("fake-value");
  await form.getByLabel("Allowed hosts").fill("api.example.com");
  await form.getByRole("button", { name: "Add secret" }).click();
  await expect(form.getByRole("alert")).toContainText("Capital letters");
  expect(await calls(page, "add_secret")).toEqual([]);

  await form.getByLabel("Name").fill("NEW_TOKEN");
  await form.getByRole("button", { name: "Add secret" }).click();
  await expect(sheet.getByRole("group", { name: "NEW_TOKEN" })).toBeVisible();
  expect(await calls(page, "add_secret")).toEqual([{ name: "NEW_TOKEN", value: "fake-value", hosts: ["api.example.com"] }]);
  await expect(form).toHaveCount(0);
  await sheet.getByRole("button", { name: "Add a secret" }).click();
  await expect(form.getByLabel("Value")).toHaveValue("");
});
