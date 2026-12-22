import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("bar Apps and MCP reuse the Settings root", async ({ page }) => {
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false },
    list_devices: { devices: [], server: "answered" }, list_apps: [],
    list_mcp_servers: [{ id: "notes", name: "Notes", url: "https://example.test/mcp", connected: true, sign_in: false, tools: ["search"] }],
    list_mcp_tools: { limit: 1, tools: [{ name: "search", description: "Search notes", enabled: true, usable: true }] },
  });
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#bar > *").first()).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("bar-shown", "settings"));
  await expect(page.locator("#set-apps")).toBeVisible();
  await page.locator("#bar > [data-bar-page]").evaluate(node => Reflect.set(window, "settingsAppsRoot", node));
  await page.locator("#set-apps").getByRole("button", { name: "Manage…" }).click();
  await expect(page.getByText("Connected", { exact: true })).toBeVisible();
  await page.locator("[data-mopen=notes]").click();
  await expect(page.getByRole("switch", { name: "Use Search" })).toBeVisible();
  expect(await page.locator("#bar > [data-bar-page]").evaluate(node => node === Reflect.get(window, "settingsAppsRoot"))).toBe(true);
  await page.keyboard.press("Escape");
  await expect(page.getByText("Connected", { exact: true })).toBeVisible();
});
