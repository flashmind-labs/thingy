import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const state = { unavailable: null, can_change: true, signed_in: false, zones: [], published: null, leftover: null, can_restart: false, assistant: false };
const url = "https://thingy.example.com";
const signedIn = { ...state, signed_in: true, zones: [{ id: "z1", name: "example.com" }, { id: "z2", name: "example.org" }] };
const published = { ...state, signed_in: true, published: { url, connected: true, problem: null, share_page: true } };
const base = {
  status: linked, settings, list_devices: { devices: [], server: "answered" },
  list_webhooks: { public_url: null, http_listen: "http://[::]:47122", webhooks: [] },
  get_cloudflare: state, connect_cloudflare: signedIn,
};

async function openSettings(page: Page, name: RegExp) {
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name }).click();
  return sheet;
}

async function openCloudflare(page: Page) {
  const sheet = await openSettings(page, /^Apps/);
  await sheet.locator('[data-integration="cloudflare"]').click();
  return sheet.getByRole("group", { name: "Cloudflare" });
}

const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(c => c.command === name).map(c => c.args), command);

const shot = async (page: Page, name: string) => {
  if (process.env.CLOUDFLARE_SCREENS) await page.getByRole("dialog", { name: "Settings" }).screenshot({ path: `${process.env.CLOUDFLARE_SCREENS}/${name}.png` });
};

test("sign in once, publish from Integrations, stop, start again and sign out", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await openDesktop(page, {
    ...base, publish_on_cloudflare: { state: published, in_use: [] }, stop_cloudflare: { ...signedIn, leftover: url, can_restart: true },
    restart_cloudflare: published, sign_out_cloudflare: { ...published, signed_in: false },
  });
  const card = await openCloudflare(page);
  await expect(card).toContainText("Requested scopes");
  await shot(page, "1-sign-in");
  await card.getByRole("button", { name: "Sign in with Cloudflare" }).click();

  await card.getByLabel("Name").fill("not a name");
  await expect(card.getByRole("button", { name: "Publish" })).toBeDisabled();
  await card.getByLabel("Name").fill("thingy");
  await expect(card.getByLabel("Domain")).toHaveValue("z1");
  await shot(page, "2-pick");
  await card.getByRole("button", { name: "Publish" }).click();

  await expect(card).toContainText("Only webhooks and the page of share links are open");
  expect(await calls(page, "publish_on_cloudflare")).toEqual([{ zone: "z1", name: "thingy", replace: false }]);
  await shot(page, "3-published");
  await card.getByRole("button", { name: "Stop publishing" }).click();
  await expect(card).toContainText("still set up on Cloudflare");
  await expect(card.getByRole("button", { name: "Sign in with Cloudflare" })).toHaveCount(0);
  await shot(page, "6-stopped");
  await card.getByRole("button", { name: "Start again" }).click();
  await expect(card).toContainText("Only webhooks and the page of share links are open");
  await card.getByRole("button", { name: "Sign out" }).click();
  await expect(card.getByRole("button", { name: "Sign out" })).toHaveCount(0);
  await expect(card).toContainText("Only webhooks and the page of share links are open");
});

test("the assistant uses the sign-in only while its switch is on", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await openDesktop(page, {
    ...base, set_cloudflare_assistant: { ...signedIn, assistant: true }, set_app_permissions: null,
    app_tools: { level: "ask", tools: [
      { tool: "MCP_CLOUDFLARE-ACCOUNT_SEARCH", name: "search", label: "Search", kind: "reads", allowed: true },
      { tool: "MCP_CLOUDFLARE-ACCOUNT_EXECUTE", name: "execute", label: "Execute", kind: "acts", allowed: false },
    ] },
  });
  const card = await openCloudflare(page);
  const use = card.getByRole("switch", { name: "Let the assistant use Cloudflare" });
  await expect(card.getByRole("button", { name: "Sign in with Cloudflare" })).toBeVisible();
  await expect(use).toHaveCount(0);
  await card.getByRole("button", { name: "Sign in with Cloudflare" }).click();
  await expect(use).not.toBeChecked();
  await expect(card.locator("[data-tool]")).toHaveCount(0);
  await use.click();
  await expect(use).toBeChecked();
  expect(await calls(page, "set_cloudflare_assistant")).toEqual([{ on: true }]);
  await expect(card.locator('[data-tool$="SEARCH"]')).toContainText("Allowed");
  await shot(page, "7-assistant");
  await card.getByRole("radiogroup", { name: "Execute" }).getByRole("radio", { name: "Allow" }).click();
  await expect.poll(() => calls(page, "set_app_permissions")).toEqual([{ slug: "mcp_cloudflare-account", level: "ask", allowed: ["MCP_CLOUDFLARE-ACCOUNT_EXECUTE"] }]);
});

test("Webhooks shows the address Cloudflare set, and leads to its page", async ({ page }) => {
  await openDesktop(page, { ...base, get_cloudflare: published, list_webhooks: { ...base.list_webhooks, public_url: url } });
  const sheet = await openSettings(page, /^Webhooks/);
  const field = sheet.getByRole("textbox", { name: /^Public URL/ });
  await expect(field).toHaveValue(url);
  await expect(field).toBeDisabled();
  await shot(page, "5-webhooks");
  await sheet.getByRole("button", { name: "Open Cloudflare" }).click();
  await expect(sheet.getByRole("group", { name: "Cloudflare" })).toContainText(url);
});

test("an address from before share links says how to open them", async ({ page }) => {
  await openDesktop(page, { ...base, get_cloudflare: { ...published, published: { ...published.published, share_page: false } } });
  const card = await openCloudflare(page);
  await expect(card).toContainText("Only webhooks are open. To share chats too, stop publishing, then publish again.");
});

test("a name in use is replaced only when the owner says so", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await openDesktop(page, {
    ...base, get_cloudflare: signedIn,
    publish_on_cloudflare: { state: signedIn, in_use: [{ kind: "A", content: "192.0.2.1" }] },
  });
  const card = await openCloudflare(page);
  await card.getByRole("button", { name: "Publish" }).click();
  await expect(card).toContainText("already points to A 192.0.2.1. Replace it?");
  await shot(page, "4-in-use");
  await card.getByRole("button", { name: "Replace" }).click();
  await expect.poll(async () => (await calls(page, "publish_on_cloudflare")).at(-1)).toEqual({ zone: "z1", name: "thingy", replace: true });
});

test("a refusal shows the state as it is now, such as a sign-in that ran out", async ({ page }) => {
  await openDesktop(page, base);
  const card = await openCloudflare(page);
  await card.getByRole("button", { name: "Sign in with Cloudflare" }).click();
  await page.evaluate(() => window.__navigation.rejectWith("publish_on_cloudflare", "Sign in with Cloudflare first."));
  await card.getByRole("button", { name: "Publish" }).click();
  await expect(card.getByRole("alert")).toHaveText("Sign in with Cloudflare first.");
  await expect(card.getByRole("button", { name: "Sign in with Cloudflare" })).toBeVisible();
});

test("an address left on Cloudflare can be forgotten without a sign-in", async ({ page }) => {
  await openDesktop(page, { ...base, get_cloudflare: { ...state, leftover: url }, remove_cloudflare: state });
  const card = await openCloudflare(page);
  await card.getByRole("button", { name: "Forget" }).click();
  await expect(card).not.toContainText("still set up on Cloudflare");
  expect(await calls(page, "remove_cloudflare")).toEqual([{ forget: true }]);
});

test("a server from before Cloudflare publishing does not mention it", async ({ page }) => {
  await openDesktop(page, { ...base, get_cloudflare: null });
  const sheet = await openSettings(page, /^Webhooks/);
  await expect(sheet.getByRole("textbox", { name: /^Public URL/ })).toBeEnabled();
  await expect(sheet.getByRole("button", { name: "Open Cloudflare" })).toHaveCount(0);
});
