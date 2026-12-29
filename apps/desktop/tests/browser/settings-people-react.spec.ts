import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null, needs_address: false };
const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const KEY = "ab".repeat(32);
const ADDRESS = `iroh:${"3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29"}`;
const LINK = `thingy://assistant?address=${ADDRESS}&code=K7QM4X9TRP`;
const sam = { id: "m1", name: "Sam", joined_at: Date.UTC(2026, 11, 3, 12), removed: false, cost_usd: 1.5 };
const uses = [
  { shared_use: "web_search", service: "Firecrawl", shared: true },
  { shared_use: "decisions", service: "OpenRouter", shared: true },
  { shared_use: "chat_models", service: "OpenRouter", shared: false },
];
const people = { admin: true, members: [sam], invites: [], uses };
const base = { status: linked, settings, list_devices: { devices: [], server: "answered" }, list_people: people };

async function openPeople(page: Page) {
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^People/ }).click();
  return sheet;
}

const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(c => c.command === name).map(c => c.args), command);

test("the admin shares one use of a key and not another", async ({ page }) => {
  await openDesktop(page, { ...base, share_use: { ...people, uses: uses.map(use => use.shared_use === "chat_models" ? { ...use, shared: true } : use) } });
  const sheet = await openPeople(page);
  await expect(sheet.getByRole("group", { name: "Sam" })).toContainText("$1.50 on your keys");
  await expect(sheet.getByRole("switch", { name: "Share Decisions" })).toHaveAttribute("aria-checked", "true");
  const chat = sheet.getByRole("switch", { name: "Share Chat models" });
  await expect(chat).toHaveAttribute("aria-checked", "false");
  await chat.click();
  await expect(chat).toHaveAttribute("aria-checked", "true");
  expect(await calls(page, "share_use")).toEqual([{ sharedUse: "chat_models", shared: true }]);
});

test("an invitation shows its link and code once", async ({ page }) => {
  await openDesktop(page, { ...base, invite_person: { link: LINK, code: "K7QM4-X9TRP", qr_svg: "<svg></svg>" } });
  const sheet = await openPeople(page);
  await sheet.getByRole("button", { name: "Invite someone" }).click();
  const form = sheet.getByRole("form", { name: "Invite someone" });
  await form.getByRole("button", { name: "Create invitation" }).click();
  await expect(form.getByRole("alert")).toHaveText("Enter a name.");
  await form.getByLabel("Name").fill(" Kim ");
  await form.getByRole("button", { name: "Create invitation" }).click();

  const invitation = sheet.getByRole("status", { name: "Invitation for Kim" });
  await expect(invitation).toContainText(LINK);
  await expect(invitation.getByRole("img", { name: "Invitation QR code" })).toBeVisible();
  expect(await calls(page, "invite_person")).toEqual([{ name: "Kim" }]);
  await invitation.getByRole("button", { name: "Dismiss" }).click();
  await expect(sheet.getByText(LINK)).toHaveCount(0);
});

test("a person is removed, then their data deleted, each once confirmed", async ({ page }) => {
  await openDesktop(page, { ...base, remove_person: { ...people, members: [{ ...sam, removed: true }] }, delete_person_data: { ...people, members: [] } });
  const sheet = await openPeople(page);
  const row = sheet.getByRole("group", { name: "Sam" });
  await row.getByRole("button", { name: "Remove: Sam" }).click();
  expect(await calls(page, "remove_person")).toEqual([]);
  await row.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(row).toContainText("Their data is still on the server");

  await row.getByRole("button", { name: "Delete data: Sam" }).click();
  await row.getByRole("button", { name: "Delete data", exact: true }).click();
  await expect(row).toHaveCount(0);
  expect(await calls(page, "delete_person_data")).toEqual([{ id: "m1" }]);
});

test("a member sees what is shared with them and nobody else", async ({ page }) => {
  await openDesktop(page, { ...base, list_people: { admin: false, members: [], invites: [], uses: [uses[0]] } });
  const sheet = await openPeople(page);
  await expect(sheet.getByText("Shared with you")).toBeVisible();
  await expect(sheet.getByText("Web search")).toBeVisible();
  await expect(sheet.getByRole("switch")).toHaveCount(0);
  await expect(sheet.getByRole("button", { name: "Invite someone" })).toHaveCount(0);
});

test("an invitation link fills in the connect screen, and joins only when asked", async ({ page }) => {
  await openDesktop(page, { status: linked, assistant: { address: null, source: null, key: KEY } }, "simple");
  await page.evaluate(link => window.__navigation.emit("assistant-invited", link), LINK);
  const connect = page.getByRole("dialog", { name: "Hi, I am Thingy" });
  await expect(connect).toContainText("You are invited to someone's server");
  expect(await calls(page, "connect_assistant")).toEqual([]);
  await connect.getByRole("button", { name: "Join", exact: true }).click();
  await expect.poll(() => calls(page, "connect_assistant")).toEqual([{ address: ADDRESS, code: "K7QM4X9TRP" }]);
  await expect(connect).toHaveCount(0);
});
