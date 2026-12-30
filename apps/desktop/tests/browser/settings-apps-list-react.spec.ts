import { expect, test } from "@playwright/test";
import { openDesktop, openSettings } from "./harness.ts";

const app = { slug: "mail", name: "Mail", description: "Messages", logo_url: null, connected: true, configured: true, kind: "composio" };
const server = { id: "notes", name: "Notes", url: "https://example.test/mcp", connected: true, sign_in: false, tools: ["search"], icon_url: null };

test("a token typed into the add form is sent once and not kept", async ({ page }) => {
  await openDesktop(page, { settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server], add_mcp_server_with: server });
  const settings = await openSettings(page);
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

test("a failed sign-in shows on the server's row, and a server that is not connected still opens", async ({ page }) => {
  const expired = { ...server, connected: false, sign_in: true, tools: [], transport: { kind: "http", url: server.url, auth: { kind: "sign_in" } } };
  await openDesktop(page, { settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [expired], list_mcp_tools: { tools: [] } });
  await page.evaluate(() => window.__navigation.rejectWith("connect_mcp_server", "Notes offers no browser sign-in."));
  const settings = await openSettings(page);
  await settings.getByRole("button", { name: /^Apps/ }).click();
  const row = settings.locator("[data-mopen=notes]");
  await row.getByRole("button", { name: "Sign in" }).click();
  await expect(row.getByRole("alert")).toHaveText("Notes offers no browser sign-in.");
  await row.click();
  await expect(settings.getByRole("button", { name: "Change sign-in" })).toBeVisible();
});

test("a command server is split into its words, runs on this Mac unless moved, and gets the saved secrets picked for it", async ({ page }) => {
  const stdio = { ...server, id: "files", name: "Filesystem", url: "npx -y @modelcontextprotocol/server-filesystem '/srv/my files'", transport: { kind: "stdio", command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "/srv/my files"], env: ["API_KEY"], place: "mac" }, process: { kind: "stopped" } };
  await openDesktop(page, { settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [app], list_mcp_servers: [server], add_mcp_server_with: stdio, list_secrets: [{ name: "GITHUB_TOKEN", hosts: ["api.github.com"], created_at: 0, updated_at: 0, unreadable: false, always: [] }] });
  const settings = await openSettings(page);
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
  const launch = { command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "/srv/my files"], env: [{ name: "API_KEY", value: "secret" }], place: "mac", computer: null };
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "add_mcp_server_with").map(call => call.args))).toEqual([{ name: "Filesystem", transport: { kind: "stdio_with_secrets", ...launch, secrets: ["GITHUB_TOKEN"] } }]);
  await expect(settings.locator("[data-mopen=files]")).toContainText("npx -y @modelcontextprotocol/server-filesystem '/srv/my files'");
});

test("kitesurf cdp toggle under integrations turns remote cdp on and off", async ({ page }) => {
  await openDesktop(page, {
    settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false },
    list_apps: [app],
    list_mcp_servers: [server],
    get_kitesurf: { unavailable: null, can_change: true, enabled: false },
    set_kitesurf: { unavailable: null, can_change: true, enabled: true },
  });
  const settings = await openSettings(page);
  await settings.getByRole("button", { name: /^Apps/ }).click();
  const row = settings.locator("[data-integration=kitesurf]");
  await expect(row.locator("img")).toHaveJSProperty("naturalWidth", 32);
  await expect(row).toContainText("wss://kitesurf.dev/devtools/browser");
  const toggle = row.getByRole("switch", { name: "Use Kitesurf CDP" });
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_kitesurf").map(call => call.args))).toEqual([{ enabled: true }]);
});
