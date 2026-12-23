import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const base = { status: linked, settings, list_devices: { devices: [], server: "answered" }, custom_instructions: "Keep replies short.", set_custom_instructions: "Call me Sam." };

test("the saved instructions show, and Save sends the change", async ({ page }) => {
  await openDesktop(page, base);
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Instructions/ }).click();
  const box = sheet.getByLabel("Your instructions");
  const save = sheet.getByRole("button", { name: "Save" });
  await expect(box).toHaveValue("Keep replies short.");
  await expect(save).toBeDisabled();

  await box.fill("Call me Sam.");
  await save.click();
  await expect(save).toBeDisabled();
  expect(await page.evaluate(() => window.__navigation.calls().filter(c => c.command === "set_custom_instructions").map(c => c.args))).toEqual([{ text: "Call me Sam." }]);
  if (process.env.INSTRUCTIONS_SCREENS) await sheet.screenshot({ path: `${process.env.INSTRUCTIONS_SCREENS}/instructions.png` });
});
