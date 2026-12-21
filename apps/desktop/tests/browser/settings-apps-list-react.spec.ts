import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const app = { slug: "mail", name: "Mail", description: "Messages", logo_url: null, connected: true, configured: true, kind: "composio" };
const server = { id: "notes", name: "Notes", url: "https://example.test/mcp", connected: true, sign_in: false, tools: ["search"], icon_url: null };
test("live list refresh keeps MCP draft, focus and selection", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server], add_mcp_server_with: server });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.getByRole("button", { name: "Add custom app" }).click();
  const name = settings.getByRole("textbox", { name: "Name" }), url = settings.getByRole("textbox", { name: "Server URL" });
  await name.fill("My notes");
  await url.fill("https://example.test/mcp");
  await url.evaluate(el => { if (el instanceof HTMLInputElement) { el.setSelectionRange(3, 7); Reflect.set(window, "mcpDraft", el); } });
  const reads = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "list_mcp_servers").length);
  await page.evaluate(() => window.__navigation.emit("mcp-signed-in", null));
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "list_mcp_servers").length)).toBeGreaterThan(reads);
  await expect(name).toHaveValue("My notes");
  await expect(url).toHaveValue("https://example.test/mcp");
  expect(await url.evaluate(el => el === Reflect.get(window, "mcpDraft") && document.activeElement === el && el instanceof HTMLInputElement && el.selectionStart === 3 && el.selectionEnd === 7)).toBe(true);
  await url.press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").map(call => call.args))).toEqual([{ name: "My notes", transport: { kind: "http", url: "https://example.test/mcp", auth: { kind: "none" } } }]);
});

test("a token typed into the add form is sent once and not kept", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server], add_mcp_server_with: server });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.getByRole("button", { name: "Add custom app" }).click();
  await settings.getByRole("textbox", { name: "Name" }).fill("My notes");
  await settings.getByRole("textbox", { name: "Server URL" }).fill("https://example.test/mcp");
  await settings.getByRole("combobox", { name: "Auth" }).selectOption("bearer");
  const token = settings.locator("#mtoken");
  await expect(token).toHaveAttribute("type", "password");
  await token.fill(" secret-token ");
  await token.press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").map(call => call.args))).toEqual([{ name: "My notes", transport: { kind: "http", url: "https://example.test/mcp", auth: { kind: "bearer", token: "secret-token" } } }]);
  await settings.getByRole("button", { name: "Add custom app" }).click();
  await expect(settings.getByRole("combobox", { name: "Auth" })).toHaveValue("none");
  await settings.getByRole("combobox", { name: "Auth" }).selectOption("bearer");
  await expect(settings.locator("#mtoken")).toHaveValue("");
});

test("connected list rows open with the keyboard", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server], list_mcp_tools: { limit: 5, tools: [{ name: "search", description: "", enabled: true, usable: true }, { name: "write", description: "", enabled: false, usable: true }] } });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.locator("[data-mopen=notes]").focus();
  await page.keyboard.press("Enter");
  await expect(settings.getByText("1 of 2 on")).toBeVisible();
});

test("pending MCP add completes after Settings is reopened", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server], add_mcp_server_with: server });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  let settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.getByRole("button", { name: "Add custom app" }).click();
  await settings.getByRole("textbox", { name: "Name" }).fill("My notes");
  await settings.getByRole("textbox", { name: "Server URL" }).fill("https://example.test/mcp");
  await page.evaluate(() => window.__navigation.hold("add_mcp_server_with"));
  await settings.getByRole("button", { name: /Add server/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").length)).toBe(1);
  await page.keyboard.press("Escape");
  await expect(settings).toHaveCount(0);
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  settings = page.getByRole("dialog", { name: "Settings" });
  await expect(settings.getByRole("textbox", { name: "Name" })).toHaveValue("My notes");
  await expect(settings.getByRole("textbox", { name: "Name" })).toBeDisabled();
  await page.evaluate(() => window.__navigation.release("add_mcp_server_with"));
  await expect(settings.getByRole("button", { name: "Add custom app" })).toBeVisible();
  await expect(settings.getByRole("textbox", { name: "Name" })).toHaveCount(0);
});

test("an updated app logo retries after a previous image failed", async ({ page }) => {
  const broken = { ...app, logo_url: "https://app.test/missing.svg" };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [broken], list_mcp_servers: [server] });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  const row = settings.locator("[data-open=mail]");
  await expect(row.locator("span.dalogo svg")).toHaveCount(1);
  const logo = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='10' height='10'/%3E";
  await page.evaluate(value => { window.__navigation.respond("list_apps", [value]); window.__navigation.emit("mcp-signed-in", null); }, { ...app, logo_url: logo });
  await expect(row.locator("img.dalogo")).toHaveAttribute("src", logo);
  await expect.poll(() => row.locator("img.dalogo").evaluate(el => el instanceof HTMLImageElement && el.complete && el.naturalWidth > 0)).toBe(true);
});

test("the add form starts at the URL and names the server after its host", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server], add_mcp_server_with: server });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.getByRole("button", { name: "Add custom app" }).click();
  const name = settings.getByRole("textbox", { name: "Name" }), url = settings.getByRole("textbox", { name: "Server URL" });
  await expect(url).toBeFocused();
  expect(await settings.locator("form.dmcp input").evaluateAll(inputs => inputs.map(input => input.id))).toEqual(["murl", "mname", "mproxy"]);
  await expect(settings.getByLabel(/Proxy URL/)).toHaveAttribute("type", "text");

  await url.fill("http://127.0.0.1:8080/mcp");
  await expect(name).toHaveValue("");
  await url.press("Enter");
  await expect(name).toBeFocused();

  await url.fill("https://mcp.example.com/mcp");
  await expect(name).toHaveValue("Example");
  await url.fill("https://notes.example.com/mcp");
  await expect(name).toHaveValue("Notes");
  await url.press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").map(call => call.args))).toEqual([{ name: "Notes", transport: { kind: "http", url: "https://notes.example.com/mcp", auth: { kind: "none" } } }]);
});

test("a name the user typed stays when the URL changes", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server] });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.getByRole("button", { name: "Add custom app" }).click();
  const name = settings.getByRole("textbox", { name: "Name" }), url = settings.getByRole("textbox", { name: "Server URL" });
  await url.fill("https://notes.example.com/mcp");
  await name.fill("Team notes");
  await url.fill("https://todo.example.com/mcp");
  await expect(name).toHaveValue("Team notes");
});

test("a server shows its site's icon, and a plug when the icon fails", async ({ page }) => {
  const icon = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='10' height='10'/%3E";
  const servers = [{ ...server, icon_url: icon }, { ...server, id: "todo", name: "Todo", icon_url: "https://app.test/missing.svg" }];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: servers, list_mcp_tools: { limit: 0, tools: [] } });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await expect(settings.locator("[data-mopen=notes] img.dalogo")).toHaveAttribute("src", icon);
  await expect(settings.locator("[data-mopen=todo] span.dalogo svg")).toHaveCount(1);
  await settings.locator("[data-mopen=notes]").click();
  await expect(settings.locator(".dhead img.dalogo")).toHaveAttribute("src", icon);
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

test("refresh all reads every connected server's tools, one after another", async ({ page }) => {
  const wiki = { id: "wiki", name: "Wiki", url: "https://wiki.test/mcp", connected: true, sign_in: true, tools: ["read"], icon_url: null };
  const off = { id: "docs", name: "Docs", url: "https://docs.test/mcp", connected: false, sign_in: true, tools: [], icon_url: null };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server, wiki, off], connect_mcp_server: server });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await page.evaluate(() => window.__navigation.hold("connect_mcp_server"));
  await settings.getByRole("button", { name: "Refresh all" }).click();
  await expect(settings.getByRole("button", { name: "Refresh all" })).toBeDisabled();
  await expect(settings.locator("[data-mopen=wiki]").getByRole("button", { name: "Refresh tools" })).toBeDisabled();
  expect(await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "connect_mcp_server").length)).toBe(1);
  await page.evaluate(() => window.__navigation.release("connect_mcp_server"));
  await expect(settings.getByRole("button", { name: "Refresh all" })).toBeEnabled();
  expect(await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "connect_mcp_server").map(call => call.args))).toEqual([{ id: "notes" }, { id: "wiki" }]);
});

test("custom headers and basic auth are sent with their values, then forgotten", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server], add_mcp_server_with: server });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.getByRole("button", { name: "Add custom app" }).click();
  await settings.getByRole("textbox", { name: "Server URL" }).fill("https://notes.example.com/mcp");
  const auth = settings.getByRole("combobox", { name: "Auth" });
  await auth.selectOption("headers");
  await settings.getByRole("textbox", { name: "Header 1 name" }).fill("X-API-Key");
  await settings.getByLabel("Header 1 value").fill("k1");
  await settings.getByRole("button", { name: "Add header" }).click();
  await settings.getByRole("textbox", { name: "Header 2 name" }).fill("X-Org");
  await settings.getByLabel("Header 2 value").fill("org");
  await expect(settings.getByLabel("Header 1 value")).toHaveAttribute("type", "password");
  await settings.getByRole("button", { name: /Add server/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").map(call => call.args))).toEqual([{ name: "Notes", transport: { kind: "http", url: "https://notes.example.com/mcp", auth: { kind: "headers", headers: [{ name: "X-API-Key", value: "k1" }, { name: "X-Org", value: "org" }] } } }]);

  await settings.getByRole("button", { name: "Add custom app" }).click();
  await settings.getByRole("textbox", { name: "Server URL" }).fill("https://wiki.example.com/mcp");
  await settings.getByRole("combobox", { name: "Auth" }).selectOption("basic");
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
  await settings.getByRole("button", { name: "Add custom app" }).click();
  await settings.getByRole("radio", { name: "Command (stdio)" }).click();
  const line = settings.getByRole("textbox", { name: "Command" });
  await expect(line).toBeFocused();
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
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").map(call => call.args))).toEqual([{ name: "Filesystem", transport: { kind: "stdio", command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "/srv/my files"], env: [{ name: "API_KEY", value: "secret" }], place: "mac" } }]);
  await expect(settings.locator("[data-mopen=files]")).toContainText("npx -y @modelcontextprotocol/server-filesystem '/srv/my files'");
});

test("an error from the server shows on the add form", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server] });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  await settings.getByRole("button", { name: "Add custom app" }).click();
  await settings.getByRole("radio", { name: "Command (stdio)" }).click();
  await settings.getByRole("textbox", { name: "Command" }).fill("uvx mcp-server-git");
  await page.evaluate(() => window.__navigation.rejectWith("add_mcp_server_with", "Update Thingy's server to use this."));
  await settings.getByRole("button", { name: /Add server/ }).click();
  await expect(settings.getByText("Update Thingy's server to use this.")).toBeVisible();
  await expect(settings.getByRole("textbox", { name: "Name" })).toHaveValue("Git");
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
