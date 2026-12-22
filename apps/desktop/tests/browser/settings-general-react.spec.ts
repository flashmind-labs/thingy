import { expect, test, type Locator } from "@playwright/test";
import { openDesktop } from "./harness.ts";

/// Picks a page in the Settings sheet's left pane.
const goTo = (settings: Locator, name: string) => settings.getByRole("navigation", { name: "Settings pages" }).getByRole("button", { name, exact: true }).click();

const responses = { settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_devices: { devices: [], server: "answered" } };
const liveStatus = { link: "linked", signed_out: false, server: true, live: true, session: null };

test("voice, pause and autostart controls send the expected settings", async ({ page }) => {
  const current = responses.settings;
  await openDesktop(page, { ...responses, status: liveStatus });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  const launch = settings.getByRole("switch", { name: "Launch at login" });
  await page.evaluate(value => window.__navigation.respond("settings", value), { ...current, autostart: true });
  await launch.click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_autostart" && call.args.enabled === true))).toBe(true);
  await expect(launch).toHaveAttribute("aria-checked", "true");
  await goTo(settings, "Voice");
  await page.evaluate(value => window.__navigation.respond("settings", value), { ...current, autostart: true, notice_voice: "ask" });
  await settings.getByRole("radio", { name: "Ask first" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_notice_voice" && call.args.choice === "ask"))).toBe(true);
  await expect(settings.getByRole("radio", { name: "Ask first" })).toHaveAttribute("aria-checked", "true");
  await page.evaluate(value => window.__navigation.respond("settings", value), { ...current, autostart: true, notice_voice: "ask", send_on_pause: true });
  await settings.getByRole("radio", { name: "Send when I stop talking" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_send_on_pause" && call.args.enabled === true))).toBe(true);
  await expect(settings.getByRole("radio", { name: "Send when I stop talking" })).toHaveAttribute("aria-checked", "true");
});

test("commands and the screen switch apart, and the screen's options follow the screen", async ({ page }) => {
  const mac = { ...responses.settings, mac: true, mac_access: { commands: true, screen: true }, background: { on: false, bring_forward: true } };
  await openDesktop(page, { ...responses, settings: mac });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await goTo(settings, "Computer");
  const commands = settings.getByRole("switch", { name: "Run commands and use files" });
  const screen = settings.getByRole("switch", { name: "See and control the screen" });
  const background = settings.getByRole("switch", { name: "Work in the background" });
  await expect(commands).toHaveAttribute("aria-checked", "true");
  await expect(screen).toHaveAttribute("aria-checked", "true");
  await expect(background).toBeVisible();

  await page.evaluate(value => window.__navigation.respond("settings", value), { ...mac, mac_access: { commands: true, screen: false } });
  await screen.click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_mac_access" && JSON.stringify(call.args.access) === JSON.stringify({ commands: true, screen: false })))).toBe(true);
  await expect(screen).toHaveAttribute("aria-checked", "false");
  await expect(commands).toHaveAttribute("aria-checked", "true");
  await expect(settings.getByText("Thingy cannot see the screen or use the mouse and keyboard")).toBeVisible();
  await expect(background).toHaveCount(0);

  await page.evaluate(value => window.__navigation.respond("settings", value), { ...mac, mac_access: { commands: false, screen: false } });
  await commands.click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_mac_access" && JSON.stringify(call.args.access) === JSON.stringify({ commands: false, screen: false })))).toBe(true);
  await expect(settings.getByText("Thingy cannot run commands or use files on this Mac")).toBeVisible();
});

test("the privacy shield sits on the Computer page with a compact list of blocked apps", async ({ page }) => {
  const shielded = { ...responses.settings, mac: true, mac_access: { commands: true, screen: true }, privacy: { on: true, blocked: ["Signal", "1Password"] } };
  await openDesktop(page, { ...responses, settings: shielded });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await expect(settings.getByRole("switch", { name: "Privacy shield" })).toHaveCount(0);
  await goTo(settings, "Computer");
  const blocked = settings.getByRole("list", { name: "Blocked apps" });
  await expect(blocked.getByRole("listitem")).toHaveText(["Signal×", "1Password×"]);

  await page.evaluate(value => window.__navigation.respond("settings", value), { ...shielded, privacy: { on: true, blocked: ["1Password"] } });
  await settings.getByRole("button", { name: "Unblock Signal" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_privacy" && JSON.stringify(call.args.shield) === JSON.stringify({ on: true, blocked: ["1Password"] })))).toBe(true);
  await expect(blocked.getByRole("listitem")).toHaveText(["1Password×"]);

  await page.evaluate(value => window.__navigation.respond("settings", value), { ...shielded, privacy: { on: true, blocked: ["1Password", "Messages"] } });
  await settings.getByRole("textbox", { name: "Block an app" }).fill("Messages");
  await settings.getByRole("textbox", { name: "Block an app" }).press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_privacy" && JSON.stringify(call.args.shield) === JSON.stringify({ on: true, blocked: ["1Password", "Messages"] })))).toBe(true);
  await expect(blocked.getByRole("listitem")).toHaveText(["1Password×", "Messages×"]);
});
