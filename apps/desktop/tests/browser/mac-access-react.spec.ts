import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false, mac: true, mac_access: { commands: true, screen: true } };
const none = { accessibility: false, screen_recording: false, full_disk: false, microphone: false };

/// Opens the window in the Quiet skin with `missing` reported at launch and `granted` as what
/// macOS answers each check.
async function openWith(page: Page, missing: string[], granted: { accessibility: boolean; screen_recording: boolean; full_disk: boolean; microphone: boolean }) {
  await page.setViewportSize({ width: 1200, height: 800 });
  await page.addInitScript(() => localStorage.setItem("thingy.skin", "quiet"));
  await openDesktop(page, { settings, list_devices: { devices: [], server: "answered" }, desktop_access: missing, desktop_permissions: granted }, "simple");
  return page.getByRole("dialog", { name: "Set up Mac access" });
}

const called = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name), command);

test("with both missing the sheet walks through each permission", async ({ page }) => {
  const errors = pageErrors(page);
  const sheet = await openWith(page, ["Accessibility", "ScreenRecording"], none);
  await expect(sheet).toBeVisible();
  await expect(sheet.getByRole("listitem", { name: "Accessibility: off" })).toContainText("then turn on Thingy in the list");
  await expect(sheet.getByRole("listitem", { name: "Screen Recording: off" })).toBeVisible();
  await expect(sheet).toContainText("macOS may ask to quit and reopen Thingy");
  if (process.env.THINGY_SCREENS) await page.screenshot({ path: join(process.env.THINGY_SCREENS, "mac-access-sheet.png") });

  await sheet.getByRole("button", { name: "Allow Accessibility" }).click();
  await expect.poll(async () => (await called(page, "desktop_open_settings")).map(call => call.args.permission)).toEqual(["Accessibility"]);
  await expect(sheet.getByRole("button", { name: "Allow Accessibility" })).toHaveText("Open again");

  // The switch goes on in System Settings: the next check ticks the step off.
  await page.evaluate(() => window.__navigation.respond("desktop_permissions", { accessibility: true, screen_recording: false, full_disk: false, microphone: false }));
  await expect(sheet.getByRole("listitem", { name: "Accessibility: on" })).toBeVisible();

  await expect(sheet.getByRole("button", { name: "Reopen Thingy" })).toHaveCount(0);
  await sheet.getByRole("button", { name: "Allow Screen Recording" }).click();
  await sheet.getByRole("button", { name: "Reopen Thingy" }).click();
  await expect.poll(async () => (await called(page, "desktop_relaunch")).length).toBe(1);

  // Full Disk Access has no prompt: its own command opens the page.
  await sheet.getByRole("button", { name: "Allow Full Disk Access" }).click();
  await expect.poll(async () => (await called(page, "desktop_allow_full_disk")).length).toBe(1);

  // The microphone is asked for by macOS's own prompt, not a page of System Settings.
  await sheet.getByRole("button", { name: "Allow Microphone" }).click();
  await expect.poll(async () => (await called(page, "desktop_allow_microphone")).length).toBe(1);
  expect((await called(page, "desktop_open_settings")).map(call => call.args.permission)).toEqual(["Accessibility", "ScreenRecording"]);
  await page.evaluate(() => window.__navigation.respond("desktop_permissions", { accessibility: true, screen_recording: false, full_disk: false, microphone: true }));
  await expect(sheet.getByRole("listitem", { name: "Microphone: on" })).toBeVisible();
  expect(errors).toEqual([]);
});

test("the Chrome step checks Chrome only when asked and turns its switch on", async ({ page }) => {
  const errors = pageErrors(page);
  const sheet = await openWith(page, ["Accessibility"], { accessibility: false, screen_recording: true, full_disk: true, microphone: true });
  const chrome = sheet.getByRole("listitem", { name: "Chrome pages: off" });
  await expect(chrome).toContainText("Chrome pages (optional)");
  await page.waitForTimeout(1600);
  expect((await called(page, "desktop_chrome")).length).toBe(0);

  await page.evaluate(() => window.__navigation.respond("desktop_chrome", "ChromeJavaScript"));
  await sheet.getByRole("button", { name: "Check Chrome pages" }).click();
  await expect(chrome).toContainText("View > Developer > Allow JavaScript from Apple Events");
  await sheet.getByRole("button", { name: "Turn on Chrome pages" }).click();
  await expect.poll(async () => (await called(page, "desktop_open_settings")).map(call => call.args.permission)).toEqual(["ChromeJavaScript"]);

  await page.evaluate(() => window.__navigation.respond("desktop_chrome", "Ready"));
  await expect(sheet.getByRole("listitem", { name: "Chrome pages: on" })).toBeVisible();
  expect(errors).toEqual([]);
});
