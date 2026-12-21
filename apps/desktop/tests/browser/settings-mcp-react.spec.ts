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
  await expect(settings.getByRole("button", { name: "Add custom app" })).toBeVisible();
});

test("late tool results do not replace a reopened server", async ({ page }) => {
  const settings = await openServer(page);
  await page.evaluate(() => window.__navigation.hold("set_mcp_tool"));
  await page.evaluate(value => window.__navigation.respond("set_mcp_tool", value), { ...tools, tools: tools.tools.map(tool => ({ ...tool, enabled: false })) });
  await settings.getByRole("switch", { name: "Use Search" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_mcp_tool"))).toBe(true);
  await page.keyboard.press("Escape");
  await expect(settings.getByText("Connected", { exact: true })).toBeVisible();
  await settings.locator("[data-mopen=notes]").click();
  const search = settings.getByRole("switch", { name: "Use Search" });
  await expect(search).toHaveAttribute("aria-checked", "true");
  await page.evaluate(() => window.__navigation.release("set_mcp_tool"));
  await expect(search).toHaveAttribute("aria-checked", "true");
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

test("the server header refreshes its tools and lists them again", async ({ page }) => {
  const settings = await openServer(page);
  await expect(settings.getByText("1 of 2 on")).toBeVisible();
  const more = { tools: [...tools.tools, { name: "find", description: "Find notes", enabled: true, usable: true }] };
  await page.evaluate(([listed, connected]) => { window.__navigation.respond("list_mcp_tools", listed); window.__navigation.respond("connect_mcp_server", connected); }, [more, { ...server, tools: ["search", "find"] }] as const);
  await settings.getByRole("button", { name: "Refresh tools" }).click();
  await expect(settings.getByText("2 of 3 on")).toBeVisible();
  await expect(settings.getByRole("switch", { name: "Use Write" })).toHaveAttribute("aria-checked", "false");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "connect_mcp_server").map(call => call.args))).toEqual([{ id: "notes" }]);

  await page.evaluate(() => window.__navigation.rejectWith("connect_mcp_server", "Thingy could not connect to Notes. Check the URL."));
  await settings.getByRole("button", { name: "Refresh tools" }).click();
  await expect(settings.getByRole("alert")).toHaveText("Tools did not refresh: Thingy could not connect to Notes. Check the URL.");
  await expect(settings.getByText("2 of 3 on")).toBeVisible();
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
  await expect(settings.getByRole("combobox", { name: "Auth" })).toHaveValue("headers");
  await expect(settings.getByRole("textbox", { name: "Header 1 name" })).toHaveValue("X-API-Key");
  await settings.getByRole("combobox", { name: "Auth" }).selectOption("bearer");
  await settings.locator("#matoken").fill("new-token");
  const changed = { ...server, transport: { kind: "http", auth: { kind: "bearer" } }, process: null };
  await page.evaluate(value => { window.__navigation.respond("set_mcp_auth", value); window.__navigation.respond("list_mcp_servers", [value]); }, changed);
  await settings.getByRole("button", { name: "Save and connect" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_mcp_auth").map(call => call.args))).toEqual([{ id: "notes", auth: { kind: "bearer", token: "new-token" } }]);
  await expect(settings.getByText("Bearer token")).toBeVisible();
  await expect(settings.getByRole("button", { name: "Change sign-in" })).toBeVisible();
});

test("a stdio server shows its command, variables, place and why it failed", async ({ page }) => {
  const stdio = { ...server, url: "npx -y pkg", transport: { kind: "stdio", command: "npx", args: ["-y", "pkg"], env: ["API_KEY", "TEAM"], place: "server" }, process: { kind: "failed", reason: "npx: command not found" } };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [], list_mcp_servers: [stdio], list_mcp_tools: tools });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.locator("[data-mopen=notes]").click();
  const connection = settings.locator(".dconn").filter({ hasText: "Runs on" });
  await expect(connection).toContainText("npx -y pkg");
  await expect(connection).toContainText("API_KEY, TEAM");
  await expect(connection).toContainText("Thingy server");
  await expect(connection.getByRole("alert")).toHaveText("npx: command not found");
  await expect(settings.getByRole("button", { name: "Change sign-in" })).toHaveCount(0);
});

test("long tool lists scroll without moving server details", async ({ page }) => {
  const many = Array.from({ length: 60 }, (_, i) => ({ ...tools.tools[0], name: `action_${i}` }));
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    list_apps: [], list_mcp_servers: [{ ...server, tools: many.map(tool => tool.name) }],
    list_mcp_tools: { tools: many },
  });
  await page.locator("#side").getByRole("button", { name: "Apps", exact: true }).click();
  await page.locator("#bar").getByRole("button", { name: /Notes/ }).click();

  const list = page.getByRole("region", { name: "Tools" });
  await expect(list).toBeVisible();
  await expect(page.getByRole("button", { name: "Remove server" })).toBeInViewport();
  const row = list.locator(".daction").first();
  const height = await row.evaluate(el => el.clientHeight);
  expect(await list.evaluate(el => el.clientHeight) % height).toBe(0);

  await page.emulateMedia({ reducedMotion: "reduce" });
  await row.hover();
  await page.mouse.wheel(0, 100);
  await expect.poll(() => list.evaluate(el => el.scrollTop)).toBe(height);
  await page.mouse.wheel(0, -100);
  await expect.poll(() => list.evaluate(el => el.scrollTop)).toBe(0);

  await list.focus();
  await page.keyboard.press("End");
  await expect(list.getByRole("switch").last()).toBeInViewport();
  await expect(list.getByRole("switch").first()).not.toBeInViewport();
  await expect(page.getByRole("button", { name: "Rename", exact: true })).toBeInViewport();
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
  await settings.getByRole("button", { name: "Remove proxy" }).click();
  await expect(settings.getByRole("button", { name: "Add proxy" })).toBeVisible();
  expect(await page.evaluate(() => window.__navigation.calls().filter(c => c.command === "set_mcp_proxy").map(c => c.args))).toEqual([{ id: entry.id, proxy }, { id: entry.id, proxy: null }]);
});
