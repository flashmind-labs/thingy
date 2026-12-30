import { expect, test } from "@playwright/test";
import { openDesktop, openSettings } from "./harness.ts";

const server = { id: "notes", name: "Notes", url: "https://example.test/mcp", connected: true, sign_in: false, tools: ["search", "write"], icon_url: null };
const tools = { tools: [{ name: "search", description: "Search notes", enabled: true, usable: true }, { name: "write", description: "Write notes", enabled: false, usable: true }] };
async function openServer(page: import("@playwright/test").Page, entry: typeof server = server) {
  await openDesktop(page, { settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [], list_mcp_servers: [entry], list_mcp_tools: tools });
  const settings = await openSettings(page);
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.locator("[data-mopen=notes]").click();
  await expect(settings.getByRole("switch", { name: "Use Search" })).toBeVisible();
  await expect(settings.locator(".dalogo")).toHaveCount(1);
  await expect(settings.locator(".dset-crumbs .dalogo")).toBeVisible();
  return settings;
}
test("MCP tools update in place, turn on without a cap and remove", async ({ page }) => {
  const settings = await openServer(page);
  const search = settings.getByRole("switch", { name: "Use Search" });
  await search.focus();
  await search.evaluate(el => Reflect.set(window, "searchSwitch", el));
  await page.evaluate(value => window.__navigation.respond("set_mcp_tool", value), { ...tools, tools: tools.tools.map(tool => tool.name === "search" ? { ...tool, enabled: false } : tool) });
  await search.click();
  await expect(search).toHaveAttribute("aria-checked", "false");
  expect(await search.evaluate(el => el === Reflect.get(window, "searchSwitch") && document.activeElement === el)).toBe(true);
  await page.evaluate(value => window.__navigation.respond("set_mcp_tool", value), tools);
  await search.click();
  await expect(search).toHaveAttribute("aria-checked", "true");
  await expect(settings.getByText("1 of 2 on")).toBeVisible();
  await expect(settings.getByText(/up to/)).toHaveCount(0);
  await settings.getByRole("switch", { name: "Use Write" }).click();
  await expect(settings.getByRole("button", { name: "Turn on" })).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_mcp_tool" && call.args.tool === "write" && call.args.enabled === true))).toBe(true);
  await settings.getByRole("button", { name: "Remove server" }).click();
  await expect(settings.getByText("Thingy stops using this server")).toBeVisible();
  await settings.getByRole("button", { name: "Remove", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "remove_mcp_server" && call.args.id === "notes"))).toBe(true);
  await expect(settings.getByRole("button", { name: "New connection" })).toBeVisible();
});
