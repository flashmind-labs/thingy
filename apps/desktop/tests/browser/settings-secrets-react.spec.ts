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

test("secrets list by name with their hosts, and an unreadable one asks to be entered again", async ({ page }) => {
  await openDesktop(page, base);
  const sheet = await openSecrets(page);
  await expect(sheet).toContainText("The assistant never sees the values");
  const card = sheet.getByRole("group", { name: "EXAMPLE_TOKEN" });
  await expect(card).toContainText("api.example.com, *.example.com");
  await expect(card).toContainText("Updated");
  const old = sheet.getByRole("group", { name: "OLD_TOKEN" });
  await expect(old).toContainText("Enter it again");
  await expect(old.getByRole("button", { name: "Enter again" })).toBeVisible();
  if (process.env.SECRETS_SCREENS) await sheet.screenshot({ path: `${process.env.SECRETS_SCREENS}/secrets.png` });
});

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

test("a refusal shows the server's words", async ({ page }) => {
  await openDesktop(page, base);
  await page.evaluate(() => window.__navigation.rejectWith("add_secret", "PATH is a name Thingy sets"));
  const sheet = await openSecrets(page);
  await sheet.getByRole("button", { name: "Add a secret" }).click();
  const form = sheet.getByRole("form", { name: "Add a secret" });
  await form.getByLabel("Name").fill("PATH");
  await form.getByLabel("Value").fill("fake-value");
  await form.getByLabel("Allowed hosts").fill("api.example.com");
  await form.getByRole("button", { name: "Add secret" }).click();
  await expect(form.getByRole("alert")).toHaveText("PATH is a name Thingy sets");
});

test("editing sends only the changed hosts, and delete asks first", async ({ page }) => {
  await openDesktop(page, { ...base, update_secret: secret("EXAMPLE_TOKEN", ["api.example.com"]) });
  const sheet = await openSecrets(page);
  const card = sheet.getByRole("group", { name: "EXAMPLE_TOKEN" });
  await card.getByRole("button", { name: "Edit" }).click();
  await card.getByLabel("Allowed hosts").fill("api.example.com");
  await card.getByRole("button", { name: "Save" }).click();
  await expect(card.getByRole("form")).toHaveCount(0);
  await expect(card).toContainText("api.example.com");
  await expect(card).not.toContainText("*.example.com");
  expect(await calls(page, "update_secret")).toEqual([{ name: "EXAMPLE_TOKEN", hosts: ["api.example.com"], value: null }]);

  await card.getByRole("button", { name: "Delete" }).click();
  expect(await calls(page, "delete_secret")).toEqual([]);
  await card.getByRole("button", { name: "Delete" }).click();
  await expect(sheet.getByRole("group", { name: "EXAMPLE_TOKEN" })).toHaveCount(0);
  expect(await calls(page, "delete_secret")).toEqual([{ name: "EXAMPLE_TOKEN" }]);
});

test("a secret lists the hosts it is always allowed on, and Remove takes one back", async ({ page }) => {
  await openDesktop(page, { ...base, forget_secret_allow: null });
  const sheet = await openSecrets(page);
  const card = sheet.getByRole("group", { name: "EXAMPLE_TOKEN" });
  const always = card.getByRole("list", { name: "EXAMPLE_TOKEN always allowed" });
  await expect(always).toContainText("Always allowed");
  await expect(always.getByRole("listitem")).toHaveText([/api\.example\.com/]);
  await expect(sheet.getByRole("list", { name: "OLD_TOKEN always allowed" })).toHaveCount(0);
  if (process.env.SECRETS_SCREENS) await sheet.screenshot({ path: `${process.env.SECRETS_SCREENS}/secrets-always.png` });

  await always.getByRole("button", { name: "Stop always allowing EXAMPLE_TOKEN for api.example.com" }).click();
  await expect(always).toHaveCount(0);
  expect(await calls(page, "forget_secret_allow")).toEqual([{ name: "EXAMPLE_TOKEN", host: "api.example.com" }]);
});

test("with no secrets the form to add one is open", async ({ page }) => {
  await openDesktop(page, { ...base, list_secrets: [] });
  const sheet = await openSecrets(page);
  const form = sheet.getByRole("form", { name: "Add a secret" });
  await expect(form.getByLabel("Name")).toBeVisible();
  await expect(form.getByRole("button", { name: "Cancel" })).toHaveCount(0);
});
