import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const base = { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [], list_mcp_servers: [] };
const out = { unavailable: null, status: "signed_out", sign_in_url: null, tailnet: null, address: null, machines: [] };
const PAGE = "https://login.tailscale.com/a/123";
const signing = { ...out, status: "signing_in", sign_in_url: PAGE };
const connected = {
  ...out, status: "connected", tailnet: "example.com", address: "thingy.tail1.ts.net",
  machines: [{ name: "laptop", address: "laptop.tail1.ts.net", online: false }, { name: "nas", address: "nas.tail1.ts.net", online: true }],
};

async function openApps(page: Page, tailscale: unknown, more: Record<string, unknown> = {}) {
  await openDesktop(page, { ...base, get_tailscale: tailscale, ...more });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  return settings;
}

const sent = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);
const answer = (page: Page, command: string, value: unknown) => page.evaluate(([name, reply]) => window.__navigation.respond(name as string, reply), [command, value] as const);

test("the user signs in in the browser, sees the machines, and signs out once confirmed", async ({ page }) => {
  const settings = await openApps(page, out, { sign_in_tailscale: signing, sign_out_tailscale: out, open_url: null });
  const row = settings.locator("[data-integration=tailscale]");
  await expect(row).toContainText("Reach MCP servers on your tailnet");
  await expect(row.locator("img")).not.toHaveJSProperty("naturalWidth", 0);
  await row.click();

  await settings.getByRole("button", { name: "Sign in with Tailscale" }).click();
  await expect(settings.getByText("Finish signing in in your browser.", { exact: false })).toBeVisible();
  await expect.poll(() => sent(page, "open_url")).toEqual([{ url: PAGE }]);
  await answer(page, "get_tailscale", connected);

  const tailnet = settings.locator("[data-tailnet='example.com']");
  await expect(tailnet).toContainText("Connected, 2 other machines · thingy.tail1.ts.net", { timeout: 5000 });
  const machines = settings.getByRole("list", { name: "Machines on your tailnet" }).getByRole("listitem");
  await expect(machines).toHaveText(["laptoplaptop.tail1.ts.netOffline", "nasnas.tail1.ts.netOnline"]);

  await tailnet.getByRole("button", { name: "Sign out" }).click();
  await tailnet.getByRole("button", { name: "Cancel" }).click();
  expect(await sent(page, "sign_out_tailscale")).toEqual([]);
  await answer(page, "get_tailscale", out);
  await tailnet.getByRole("button", { name: "Sign out" }).click();
  await tailnet.getByRole("button", { name: "Sign out" }).click();
  await expect(settings.getByRole("button", { name: "Sign in with Tailscale" })).toBeVisible();
  expect(await sent(page, "sign_out_tailscale")).toHaveLength(1);
});

test("a server is added through Tailscale, and one already added can switch to it", async ({ page }) => {
  const nas = { id: "mcp_nas", name: "NAS", url: "http://nas:8000/mcp", connected: true, sign_in: false, tools: [], icon_url: null, transport: { kind: "http", auth: { kind: "none" } }, process: null };
  const over = { ...nas, transport: { kind: "http", auth: { kind: "none" }, proxy: "Tailscale", tailscale: true } };
  const settings = await openApps(page, connected, { add_mcp_server_with: nas, list_mcp_tools: { tools: [] }, use_tailscale_for_mcp: over });
  await settings.getByRole("button", { name: "New connection" }).click();
  await settings.getByRole("textbox", { name: "Server URL" }).fill(nas.url);
  await settings.getByRole("textbox", { name: "Name" }).fill("NAS");
  await settings.getByRole("radio", { name: "Tailscale" }).click();
  await answer(page, "list_mcp_servers", [nas]);
  await settings.getByRole("button", { name: /Add server/ }).click();
  await expect.poll(() => sent(page, "add_mcp_server_with")).toEqual([{ name: "NAS", transport: { kind: "tailscale_http", url: nas.url, auth: { kind: "none" } } }]);

  await settings.locator("[data-mopen=mcp_nas]").click();
  await settings.getByRole("button", { name: "Add proxy" }).click();
  await settings.getByRole("radio", { name: "Tailscale" }).click();
  await settings.getByRole("button", { name: "Save and connect" }).click();
  await expect(settings.locator(".dserver-setting").filter({ hasText: "Proxy" })).toContainText("Tailscale");
  expect(await sent(page, "use_tailscale_for_mcp")).toEqual([{ id: "mcp_nas" }]);
});

test("the proxy choice sends a signed-out user to sign in, and a server without Tailscale does not offer it", async ({ page }) => {
  const settings = await openApps(page, out);
  await settings.getByRole("button", { name: "New connection" }).click();
  await settings.getByRole("radio", { name: "Tailscale" }).click();
  await settings.getByRole("button", { name: "Sign in first" }).click();
  await expect(settings.getByRole("button", { name: "Sign in with Tailscale" })).toBeVisible();

  await answer(page, "get_tailscale", { ...out, unavailable: "Tailscale is not part of this server." });
  await settings.getByRole("button", { name: "Back to Apps" }).click();
  const row = settings.locator("[data-integration=tailscale]");
  await expect(row).toContainText("not part of this server");
  await expect(row).not.toHaveAttribute("role", "button");
  // The form is still open, and keeps a choice already made until another is picked.
  await settings.getByRole("radio", { name: "Custom" }).click();
  await expect(settings.getByRole("radio", { name: "Tailscale" })).toHaveCount(0);
});
