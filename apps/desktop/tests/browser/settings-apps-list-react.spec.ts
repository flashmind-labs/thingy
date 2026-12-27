import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const app = { slug: "mail", name: "Mail", description: "Messages", logo_url: null, connected: true, configured: true, kind: "composio" };
const server = { id: "notes", name: "Notes", url: "https://example.test/mcp", connected: true, sign_in: false, tools: ["search"], icon_url: null };

test("a token typed into the add form is sent once and not kept", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server], add_mcp_server_with: server });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.getByRole("button", { name: "New connection" }).click();
  await settings.getByRole("textbox", { name: "Name" }).fill("My notes");
  await settings.getByRole("textbox", { name: "Server URL" }).fill("https://example.test/mcp");
  await settings.getByRole("combobox", { name: "Sign-in" }).selectOption("bearer");
  const token = settings.locator("#mtoken");
  await expect(token).toHaveAttribute("type", "password");
  await token.fill(" secret-token ");
  await token.press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").map(call => call.args))).toEqual([{ name: "My notes", transport: { kind: "http", url: "https://example.test/mcp", auth: { kind: "bearer", token: "secret-token" } } }]);
  await settings.getByRole("button", { name: "New connection" }).click();
  await expect(settings.getByRole("combobox", { name: "Sign-in" })).toHaveValue("none");
  await settings.getByRole("combobox", { name: "Sign-in" }).selectOption("bearer");
  await expect(settings.locator("#mtoken")).toHaveValue("");
});

test("a server row refreshes its tools in place and says when that fails", async ({ page }) => {
  const off = { id: "wiki", name: "Wiki", url: "https://wiki.test/mcp", connected: false, sign_in: true, tools: [], icon_url: null };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server, off] });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  const row = settings.locator("[data-mopen=notes]");
  await expect(row.getByText("1 tool")).toBeVisible();
  await expect(settings.locator("[data-mopen=wiki]")).toHaveCount(0);

  const refreshed = { ...server, tools: ["search", "find"] };
  await page.evaluate(value => { window.__navigation.respond("connect_mcp_server", value); window.__navigation.respond("list_mcp_servers", [value]); window.__navigation.hold("connect_mcp_server"); }, refreshed);
  await row.getByRole("button", { name: "Refresh tools" }).click();
  await expect(row.getByRole("button", { name: "Refresh tools" })).toBeDisabled();
  await expect(settings.locator(".dsec", { hasText: "Connected" })).toBeVisible();
  await expect(settings.getByText("Your MCP servers")).toHaveCount(0);
  await page.evaluate(() => window.__navigation.release("connect_mcp_server"));
  await expect(row.getByText("2 tools")).toBeVisible();
  expect(await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "connect_mcp_server").map(call => call.args))).toEqual([{ id: "notes" }]);
  await expect(settings.getByText("1 of 2 on")).toHaveCount(0);

  await page.evaluate(() => window.__navigation.rejectWith("connect_mcp_server", "Notes is busy. Try again in a moment."));
  await row.getByRole("button", { name: "Refresh tools" }).click();
  await expect(row.getByRole("alert")).toHaveText("Tools did not refresh: Notes is busy. Try again in a moment.");
  await expect(row.getByRole("button", { name: "Refresh tools" })).toBeEnabled();
});

test("custom headers and basic auth are sent with their values, then forgotten", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server], add_mcp_server_with: server });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.getByRole("button", { name: "New connection" }).click();
  await settings.getByRole("textbox", { name: "Server URL" }).fill("https://notes.example.com/mcp");
  const auth = settings.getByRole("combobox", { name: "Sign-in" });
  await auth.selectOption("headers");
  await settings.getByRole("textbox", { name: "Header 1 name" }).fill("X-API-Key");
  await settings.getByLabel("Header 1 value").fill("k1");
  await settings.getByRole("button", { name: "Add header" }).click();
  await settings.getByRole("textbox", { name: "Header 2 name" }).fill("X-Org");
  await settings.getByLabel("Header 2 value").fill("org");
  await expect(settings.getByLabel("Header 1 value")).toHaveAttribute("type", "password");
  await settings.getByRole("button", { name: /Add server/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").map(call => call.args))).toEqual([{ name: "Notes", transport: { kind: "http", url: "https://notes.example.com/mcp", auth: { kind: "headers", headers: [{ name: "X-API-Key", value: "k1" }, { name: "X-Org", value: "org" }] } } }]);

  await settings.getByRole("button", { name: "New connection" }).click();
  await settings.getByRole("textbox", { name: "Server URL" }).fill("https://wiki.example.com/mcp");
  await settings.getByRole("combobox", { name: "Sign-in" }).selectOption("basic");
  await settings.getByRole("button", { name: /Add server/ }).click();
  await expect(settings.getByText("Type the user name")).toBeVisible();
  await settings.getByRole("textbox", { name: "User" }).fill("jo");
  await settings.getByLabel("Password", { exact: true }).fill("pw");
  await settings.getByRole("button", { name: /Add server/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").length)).toBe(2);
  expect(await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").map(call => call.args)[1])).toEqual({ name: "Wiki", transport: { kind: "http", url: "https://wiki.example.com/mcp", auth: { kind: "basic", user: "jo", password: "pw" } } });
});

test("a command server is split into its words and runs on this Mac unless moved", async ({ page }) => {
  const stdio = { ...server, id: "files", name: "Filesystem", url: "npx -y @modelcontextprotocol/server-filesystem '/srv/my files'", transport: { kind: "stdio", command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "/srv/my files"], env: ["API_KEY"], place: "mac" }, process: { kind: "stopped" } };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server], add_mcp_server_with: stdio });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.getByRole("button", { name: "New connection" }).click();
  await settings.getByRole("textbox", { name: "Server URL" }).fill("https://notes.example.com/mcp");
  await settings.getByRole("radio", { name: "Command", exact: true }).click();
  const line = settings.getByRole("textbox", { name: "Command" });
  await expect(line).toBeFocused();
  await expect(line).toHaveValue("");
  await expect(settings.getByText("Works only while this Mac is linked to Thingy.")).toBeVisible();
  await line.fill("npx -y @modelcontextprotocol/server-filesystem '/srv/my files'");
  await expect(settings.getByRole("textbox", { name: "Name" })).toHaveValue("Filesystem");
  await settings.getByRole("button", { name: "Add variable" }).click();
  await settings.getByRole("textbox", { name: "Variable 1 name" }).fill("API_KEY");
  await settings.getByLabel("Variable 1 value").fill("secret");
  await settings.getByRole("radio", { name: "Thingy server" }).click();
  await expect(settings.getByText("Works only while this Mac is linked to Thingy.")).toHaveCount(0);
  await settings.getByRole("radio", { name: "This Mac" }).click();
  await page.evaluate(value => window.__navigation.respond("list_mcp_servers", value), [server, stdio]);
  await line.press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").map(call => call.args))).toEqual([{ name: "Filesystem", transport: { kind: "stdio", command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "/srv/my files"], env: [{ name: "API_KEY", value: "secret" }], place: "mac", computer: null } }]);
  await expect(settings.locator("[data-mopen=files]")).toContainText("npx -y @modelcontextprotocol/server-filesystem '/srv/my files'");
});

test("a command server gets the saved secrets picked for it", async ({ page }) => {
  const stdio = { ...server, id: "files", name: "Filesystem", url: "npx -y @modelcontextprotocol/server-filesystem '/srv/my files'", transport: { kind: "stdio", command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "/srv/my files"], env: ["API_KEY"], place: "mac" }, process: { kind: "stopped" } };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server], add_mcp_server_with: stdio, list_secrets: [{ name: "GITHUB_TOKEN", hosts: ["api.github.com"], created_at: 0, updated_at: 0, unreadable: false, always: [] }] });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.getByRole("button", { name: "New connection" }).click();
  await settings.getByRole("textbox", { name: "Server URL" }).fill("https://notes.example.com/mcp");
  await settings.getByRole("radio", { name: "Command", exact: true }).click();
  const line = settings.getByRole("textbox", { name: "Command" });
  await expect(line).toBeFocused();
  await expect(line).toHaveValue("");
  await expect(settings.getByText("Works only while this Mac is linked to Thingy.")).toBeVisible();
  await line.fill("npx -y @modelcontextprotocol/server-filesystem '/srv/my files'");
  await expect(settings.getByRole("textbox", { name: "Name" })).toHaveValue("Filesystem");
  await settings.getByRole("checkbox", { name: "GITHUB_TOKEN" }).check();
  await settings.getByRole("button", { name: "Add variable" }).click();
  await settings.getByRole("textbox", { name: "Variable 1 name" }).fill("API_KEY");
  await settings.getByLabel("Variable 1 value").fill("secret");
  await settings.getByRole("radio", { name: "Thingy server" }).click();
  await expect(settings.getByText("Works only while this Mac is linked to Thingy.")).toHaveCount(0);
  await settings.getByRole("radio", { name: "This Mac" }).click();
  await page.evaluate(value => window.__navigation.respond("list_mcp_servers", value), [server, stdio]);
  await line.press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").map(call => call.args))).toEqual([{ name: "Filesystem", transport: { kind: "stdio_with_secrets", command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "/srv/my files"], env: [{ name: "API_KEY", value: "secret" }], place: "mac", computer: null, secrets: ["GITHUB_TOKEN"] } }]);
  await expect(settings.locator("[data-mopen=files]")).toContainText("npx -y @modelcontextprotocol/server-filesystem '/srv/my files'");
});

test("Composio integration saves and removes a personal API key and enables app search", async ({ page }) => {
  const unconfigured = { configured: false, user_key: false, last4: null };
  const configured = { configured: true, user_key: true, last4: "9z1a" };
  const linear = { slug: "linear", name: "Linear", description: "Issues and projects", logo_url: null, connected: false, configured: true, kind: "composio" };
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false },
    list_apps: [app],
    list_mcp_servers: [],
    get_composio_integration: unconfigured,
    set_composio_integration: configured,
    search_apps: [linear],
  });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();

  const row = settings.locator("[data-integration=composio]");
  await expect(row).toContainText("Composio");
  await expect(settings.getByRole("searchbox", { name: "Search apps" })).toHaveCount(0);

  await row.getByRole("button", { name: "Configure" }).click();
  const input = settings.locator("#composio-key");
  await expect(input).toHaveAttribute("type", "password");
  await input.fill("ak_test_key_9z1a");
  await page.evaluate(value => window.__navigation.respond("get_composio_integration", value), configured);
  await settings.getByRole("button", { name: "Save key" }).click();

  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_composio_integration").map(call => call.args))).toEqual([{ apiKey: "ak_test_key_9z1a" }]);
  await expect(row).toContainText("••••9z1a");

  const search = settings.getByRole("searchbox", { name: "Search apps" });
  await expect(search).toBeVisible();
  await search.fill("linear");
  await expect(settings.getByText("Linear")).toBeVisible();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "search_apps").map(call => call.args))).toEqual([{ query: "linear" }]);

  await page.evaluate(value => {
    window.__navigation.respond("set_composio_integration", value);
    window.__navigation.respond("get_composio_integration", value);
  }, unconfigured);
  await row.getByRole("button", { name: "Change key" }).click();
  await settings.getByRole("button", { name: "Remove key" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_composio_integration").map(call => call.args))).toEqual([{ apiKey: "ak_test_key_9z1a" }, { apiKey: null }]);
  await expect(row.getByRole("button", { name: "Configure" })).toBeVisible();
});

test("connected apps show tool counts and refresh in place like MCP servers", async ({ page }) => {
  const gmail = { slug: "gmail", name: "Gmail", description: "Read, search and send email", logo_url: null, connected: true, configured: true, kind: "composio", tool_count: 5 };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [gmail], list_mcp_servers: [] });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();

  const row = settings.locator("[data-open=gmail]");
  await expect(row.getByText("5 tools")).toBeVisible();
  await expect(settings.getByRole("button", { name: "Refresh all" })).toBeVisible();

  await page.evaluate(() => {
    window.__navigation.respond("refresh_app_tools", { level: "ask", tools: Array.from({ length: 8 }, (_, i) => ({ tool: `t${i}`, name: `t${i}`, label: `T${i}`, kind: "reads", allowed: true })) });
  });
  await row.getByRole("button", { name: "Refresh tools" }).click();
  await expect(row.getByText("8 tools")).toBeVisible();
  expect(await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "refresh_app_tools").map(call => call.args))).toEqual([{ slug: "gmail" }]);
});
