import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const responses = { status: { link: "unlinked", signed_out: true, server: false, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, mac_control: { id: "one", name: "build-box", enabled: true, status: "connected", error: null, permissions: { screen_recording: false, accessibility: false } } };
test("Appearance keeps the chosen control focused across refresh", async ({ page }) => {
  await openDesktop(page, responses);
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Appearance", exact: true }).click();
  const skin = settings.getByRole("button", { name: "Nord", exact: true });
  await skin.click();
  await expect(skin).toHaveAttribute("aria-pressed", "true");
  await skin.evaluate(el => { Reflect.set(window, "chosenSkin", el); Reflect.set(window, "appearanceHost", el.closest("#set-appearance")); });
  const reads = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "settings").length);
  await page.evaluate(() => window.__navigation.emit("link-state", "unlinked"));
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "settings").length)).toBeGreaterThan(reads);
  await expect(skin).toHaveAttribute("aria-pressed", "true");
  expect(await skin.evaluate(el => el === Reflect.get(window, "chosenSkin") && document.activeElement === el)).toBe(true);
  await page.evaluate(() => { localStorage.setItem("thingy.skin", "quiet"); window.dispatchEvent(new StorageEvent("storage", { key: "thingy.skin", newValue: "quiet" })); });
  await expect(settings.getByRole("button", { name: "Quiet", exact: true })).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Escape");
  await expect.poll(() => page.evaluate(() => { const host: unknown = Reflect.get(window, "appearanceHost"); return host instanceof HTMLElement ? host.isConnected : null; })).toBe(false);
});

test("System follows the OS live, keeps explicit themes and saves the preference across windows", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await openDesktop(page, responses);
  const root = page.locator("html");
  await expect(root).toHaveAttribute("data-skin", "classic-light");
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Appearance", exact: true }).click();
  const system = settings.getByRole("button", { name: "System", exact: true });
  await expect(system).toHaveAttribute("aria-pressed", "true");
  await page.emulateMedia({ colorScheme: "dark" });
  await expect(root).toHaveAttribute("data-skin", "classic");
  await expect(system).toHaveAttribute("aria-pressed", "true");

  const fixed = settings.getByRole("button", { name: "Classic dark" });
  await fixed.click();
  await expect(fixed).toHaveAttribute("aria-pressed", "true");
  await page.emulateMedia({ colorScheme: "light" });
  await expect(root).toHaveAttribute("data-skin", "classic");
  await system.click();
  await expect(root).toHaveAttribute("data-skin", "classic-light");
  expect(await page.evaluate(() => window.__navigation.calls().filter(c => c.command === "set_appearance").at(-1)?.args))
    .toMatchObject({ change: { skin: "system" } });

  await page.goto("https://app.test/index.html");
  await expect(root).toHaveAttribute("data-skin", "classic-light");
  await page.emulateMedia({ colorScheme: "dark" });
  await expect(root).toHaveAttribute("data-skin", "classic");
  expect(await page.evaluate(() => localStorage.getItem("thingy.skin"))).toBe("system");
});

test("the saved theme and changes from other windows stay in sync with the picker", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await openDesktop(page, { ...responses, appearance: { skin: "classic", detail: "simple", side_width: null } });
  const root = page.locator("html");
  await expect(root).toHaveAttribute("data-skin", "classic");
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Appearance", exact: true }).click();
  await expect(settings.getByRole("button", { name: "Classic dark" })).toHaveAttribute("aria-pressed", "true");
  await page.evaluate(() => window.__navigation.emit("appearance", { skin: "system", detail: "full", side_width: null }));
  await expect(settings.getByRole("button", { name: "System", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect(settings.getByRole("button", { name: "Everything" })).toHaveAttribute("aria-pressed", "true");
  await expect(root).toHaveAttribute("data-skin", "classic-light");
});
