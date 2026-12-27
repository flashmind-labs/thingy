import { expect, test } from "@playwright/test";
import { openDesktop, servePages } from "./harness.ts";

const responses = { status: { link: "unlinked", signed_out: true, server: false, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, mac_control: { id: "one", name: "build-box", enabled: true, status: "connected", error: null, permissions: { screen_recording: false, accessibility: false } } };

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

  const fixed = settings.getByRole("button", { name: "Dark", exact: true });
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

test("System switches between the light and dark themes the user picked", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await openDesktop(page, responses);
  const root = page.locator("html");
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Appearance", exact: true }).click();
  const system = settings.getByRole("button", { name: "System", exact: true });

  const nord = settings.getByRole("group", { name: "Dark theme" }).getByRole("button", { name: "Nord" });
  await nord.click();
  await expect(nord).toHaveAttribute("aria-pressed", "true");
  await expect(system).toHaveAttribute("aria-pressed", "true");
  await expect(root).toHaveAttribute("data-skin", "classic-light");
  await settings.getByRole("group", { name: "Light theme" }).getByRole("button", { name: "Warm" }).click();
  await expect(root).toHaveAttribute("data-skin", "warm");

  await page.emulateMedia({ colorScheme: "dark" });
  await expect(root).toHaveAttribute("data-skin", "nord");
  await settings.getByRole("button", { name: "Light", exact: true }).click();
  await expect(root).toHaveAttribute("data-skin", "warm");
  await system.click();
  await expect(root).toHaveAttribute("data-skin", "nord");
});

test("The title bar takes a fixed theme, and the window says what the system is after it", async ({ page }, { project }) => {
  test.skip(project.name !== "Windows", "macOS draws no title bar of its own");
  await page.emulateMedia({ colorScheme: "light" });
  await openDesktop(page, { ...responses, window_theme: "dark", appearance: { skin: "paper", dark_skin: "nord", detail: "full" } });
  const root = page.locator("html");
  await expect(root).toHaveAttribute("data-skin", "paper");
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Appearance", exact: true }).click();

  await settings.getByRole("button", { name: "System", exact: true }).click();
  await expect(root).toHaveAttribute("data-skin", "nord");
  expect(await page.evaluate(() => window.__navigation.calls().filter(c => c.command === "window_set_theme").map(c => c.args.theme))).toEqual(["light", null]);
  await page.evaluate(() => window.__navigation.emit("tauri://theme-changed", "light"));
  await expect(root).toHaveAttribute("data-skin", "paper");
});

test("The web app follows the system, drops the theme it never picked and keeps a pick", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await servePages(page);
  const root = page.locator("html");
  await page.goto("https://app.test/web.html");
  await expect(root).toHaveAttribute("data-skin", "classic-light");

  await page.evaluate(() => {
    localStorage.setItem("thingy.web.appearance.v1", JSON.stringify({ theme: "system", skin: "classic" }));
    localStorage.setItem("thingy.skin", "classic");
  });
  await page.reload();
  await expect(root).toHaveAttribute("data-skin", "classic-light");
  await page.emulateMedia({ colorScheme: "dark" });
  await expect(root).toHaveAttribute("data-skin", "classic");

  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Appearance", exact: true }).click();
  await settings.getByRole("button", { name: "Nord" }).click();
  await expect(root).toHaveAttribute("data-skin", "nord");
  await page.reload();
  await expect(root).toHaveAttribute("data-skin", "nord");
  await page.emulateMedia({ colorScheme: "light" });
  await expect(root).toHaveAttribute("data-skin", "classic-light");
});
