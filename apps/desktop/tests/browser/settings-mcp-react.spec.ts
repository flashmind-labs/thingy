import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const server = { id: "notes", name: "Notes", url: "https://example.test/mcp", connected: true, sign_in: false, tools: ["search", "write"], icon_url: null };
const tools = { tools: [{ name: "search", description: "Search notes", enabled: true, usable: true }, { name: "write", description: "Write notes", enabled: false, usable: true }] };
async function openServer(page: import("@playwright/test").Page, entry: typeof server = server) {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [], list_mcp_servers: [entry], list_mcp_tools: tools });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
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

test("a Connect that fails says so on the app's row", async ({ page }) => {
  const fastmail = { slug: "fastmail", name: "Fastmail", description: "Mail, calendar and contacts", logo_url: null, connected: false, configured: true, kind: "fastmail" };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [fastmail], list_mcp_servers: [] });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Apps", exact: true }).click();
  await page.evaluate(() => window.__navigation.rejectOnce("connect_app"));
  const fastmailRow = settings.locator(".dappr", { hasText: "Fastmail" });
  await fastmailRow.getByRole("button", { name: "Connect", exact: true }).click();
  // The list reloads after the failure, and the message stays.
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "list_apps").length)).toBeGreaterThan(1);
  await expect(settings.getByRole("alert")).toContainText("Fastmail did not connect");
  await fastmailRow.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(settings.getByRole("alert")).toHaveCount(0);
});

test("a server's tools are grouped by its hints and set to Allow or Ask", async ({ page }) => {
  const perms = { level: "ask", tools: [{ tool: "MCP_NOTES_SEARCH", name: "search", label: "Search", kind: "reads", allowed: true }, { tool: "MCP_NOTES_WRITE", name: "write", label: "Write", kind: "acts", allowed: false }] };
  const both = { ...tools, tools: tools.tools.map(tool => ({ ...tool, enabled: true })) };
  await openDesktop(page, { settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [], list_mcp_servers: [server], list_mcp_tools: both, app_tools: perms });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.locator("[data-mopen=notes]").click();
  await expect(settings.locator(".dsec", { hasText: "Runs without asking" })).toBeVisible();
  await expect(settings.locator("[data-tool=MCP_NOTES_SEARCH]").getByText("Allowed", { exact: true })).toBeVisible();
  await settings.getByRole("radiogroup", { name: "Write" }).getByRole("radio", { name: "Allow", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().find(call => call.command === "set_app_permissions")?.args ?? null)).toMatchObject({ slug: "notes", level: "ask", allowed: ["MCP_NOTES_WRITE"] });
  await expect(settings.getByRole("switch", { name: "Use Write" })).toHaveAttribute("aria-checked", "true");
});

test("an HTTP server shows its sign-in by name and changes it", async ({ page }) => {
  const headers = { ...server, transport: { kind: "http", auth: { kind: "headers", names: ["X-API-Key"] } }, process: null };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [], list_mcp_servers: [headers], list_mcp_tools: tools });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.locator("[data-mopen=notes]").click();
  await expect(settings.getByText("Custom headers: X-API-Key")).toBeVisible();
  const rows = settings.locator(".dserver-setting");
  await expect(rows.filter({ hasText: server.name }).getByRole("button", { name: "Rename" })).toBeVisible();
  await expect(rows.filter({ hasText: "X-API-Key" }).getByRole("button", { name: "Change sign-in" })).toBeVisible();
  await settings.getByRole("button", { name: "Change sign-in" }).click();
  await expect(settings.getByRole("combobox", { name: "Sign-in" })).toHaveValue("headers");
  await expect(settings.getByRole("textbox", { name: "Header 1 name" })).toHaveValue("X-API-Key");
  await settings.getByRole("combobox", { name: "Sign-in" }).selectOption("bearer");
  await settings.locator("#matoken").fill("new-token");
  const changed = { ...server, transport: { kind: "http", auth: { kind: "bearer" } }, process: null };
  await page.evaluate(value => { window.__navigation.respond("set_mcp_auth", value); window.__navigation.respond("list_mcp_servers", [value]); }, changed);
  await settings.getByRole("button", { name: "Save and connect" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_mcp_auth").map(call => call.args))).toEqual([{ id: "notes", auth: { kind: "bearer", token: "new-token" } }]);
  await expect(settings.getByText("Bearer token")).toBeVisible();
  await expect(settings.getByRole("button", { name: "Change sign-in" })).toBeVisible();
});

test("HTTP proxy can be set and removed without resending sign-in", async ({ page }) => {
  const entry = { ...server, transport: { kind: "http", auth: { kind: "bearer" } } };
  const settings = await openServer(page, entry);
  await settings.getByRole("button", { name: "Add proxy" }).click();
  const field = settings.getByLabel(/Proxy URL/);
  await expect(field).toHaveAttribute("type", "text");
  const proxy = "https://proxy.example.com";
  await field.fill(proxy);
  await page.evaluate(value => window.__navigation.respond("set_mcp_proxy", value), { ...entry, transport: { ...entry.transport, proxy } });
  await settings.getByRole("button", { name: "Save and connect" }).click();
  await expect(settings.getByText(proxy)).toBeVisible();
  await page.evaluate(value => window.__navigation.respond("set_mcp_proxy", value), entry);
  await expect(settings.locator(".dserver-setting button")).toHaveText(["", "", "", ""]);
  await expect(settings.getByRole("button", { name: "Change proxy" })).toHaveAttribute("title", "Change proxy");
  await settings.getByRole("button", { name: "Remove proxy" }).click();
  await expect(settings.getByRole("button", { name: "Add proxy" })).toBeVisible();
  expect(await page.evaluate(() => window.__navigation.calls().filter(c => c.command === "set_mcp_proxy").map(c => c.args))).toEqual([{ id: entry.id, proxy }, { id: entry.id, proxy: null }]);
});

test("a server Thingy wrote shows the file it runs, its folder, user and source", async ({ page }) => {
  const root = "/data/mcp/mcp-notes", source = "/data/workspace/mcp/notes/server.py";
  const written = { ...server, url: source, transport: { kind: "stdio", command: "uv", args: ["run", "--script", `${root}/server.py`], env: ["NOTES_KEY"], place: "server", hosted: { folder: `${root}/home`, user: "mcp-notes" } }, process: { kind: "running" } };
  const settings = await openServer(page, written);
  const fact = (title: string) => settings.locator(".dfact").filter({ has: page.getByText(title, { exact: true }) });
  await expect(fact("Command")).toContainText(`uv run --script ${root}/server.py`);
  await expect(fact("User")).toContainText("mcp-notes");
  await expect(fact("Folder")).toContainText(`${root}/home`);
  await expect(fact("Source")).toContainText(source);
  if (process.env.SHOT) await settings.screenshot({ path: process.env.SHOT });
});

const computers = { server: "answered", devices: [
  { id: "air", name: "Air", kind: "desktop", primary: true, this_device: true },
  { id: "studio", name: "Studio", kind: "desktop", primary: false, this_device: false },
  { id: "phone", name: "Pixel", kind: "phone", primary: false, this_device: false },
] };

test("a server on a computer shows which, and moves to another", async ({ page }) => {
  const local = { ...server, url: "npx files", transport: { kind: "stdio", command: "npx", args: ["files"], env: [], place: "mac", secrets: [], hosted: null, computer: { id: "air", name: "Air" } }, process: { kind: "running" } };
  const settings = await openServer(page, local);
  const row = settings.locator(".dserver-setting", { hasText: "Runs on" });
  await expect(row).toContainText("Air");
  await page.evaluate(value => window.__navigation.respond("list_devices", value), computers);
  await row.getByRole("button", { name: "Change computer" }).click();
  const pick = settings.getByRole("combobox", { name: "Runs on" });
  await expect(pick).toHaveValue("air");
  await expect(pick.getByRole("option")).toHaveText(["Air (this Mac)", "Studio"]);
  if (process.env.SHOT) await settings.screenshot({ path: `${process.env.SHOT}-move.png` });
  await expect(settings.getByRole("button", { name: "Save and connect" })).toBeDisabled();

  // It stays open and says why when the server does not start there.
  await pick.selectOption("studio");
  await page.evaluate(() => window.__navigation.rejectOnce("set_mcp_computer"));
  await settings.getByRole("button", { name: "Save and connect" }).click();
  await expect(settings.locator(".derr").first()).toBeVisible();
  await expect(pick).toHaveValue("studio");

  await page.evaluate(value => window.__navigation.respond("set_mcp_computer", value), { ...local, transport: { ...local.transport, computer: { id: "studio", name: "Studio" } } });
  await settings.getByRole("button", { name: "Save and connect" }).click();
  await expect(row).toContainText("Studio");
  expect(await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_mcp_computer").map(call => call.args).at(-1))).toEqual({ id: "notes", computer: "studio" });
});

test("a new command server can run on another computer", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_devices: computers, list_apps: [], list_mcp_servers: [], add_mcp_server_with: { server, auth_url: null } });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.getByRole("button", { name: "New connection" }).click();
  await settings.getByRole("radio", { name: "Command" }).click();
  await settings.getByRole("textbox", { name: "Command" }).fill("npx files");
  await settings.getByRole("textbox", { name: "Name" }).fill("Files");
  const place = settings.getByRole("combobox", { name: "Runs on" });
  await expect(place.getByRole("option")).toHaveText(["This Mac", "Studio", "Thingy server"]);
  await place.selectOption({ label: "Studio" });
  if (process.env.SHOT) await settings.screenshot({ path: `${process.env.SHOT}-add.png` });
  await settings.getByRole("button", { name: "Add server" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().find(call => call.command === "add_mcp_server_with")?.args ?? null)).toEqual({ name: "Files", transport: { kind: "stdio", command: "npx", args: ["files"], env: [], place: "mac", computer: "studio" } });
});
