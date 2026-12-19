import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const credits = { remaining: 622.318, used: 377.682, total: 1000 };
const shot = process.env.CREDITS_SCREEN;

test("the header shows what is left of the OpenRouter credits, with cents when opened", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { credits });
  const pill = page.getByRole("button", { name: "OpenRouter credits: $622.32 left" });
  await expect(pill).toHaveText("OpenRouter $622 left");
  // It sits at the right end of the header, left of the bell.
  const [pillBox, bellBox] = await Promise.all([pill.boundingBox(), page.locator(".nt-bell").boundingBox()]);
  expect(pillBox && bellBox && pillBox.x + pillBox.width <= bellBox.x).toBe(true);
  if (shot) await page.screenshot({ path: shot });

  await pill.click();
  const pop = page.getByRole("dialog", { name: "OpenRouter credits" });
  await expect(pop).toContainText("$622.32 remaining");
  await expect(pop).toContainText("$377.68 used · $1000.00 total");
  await page.keyboard.press("Escape");
  await expect(pop).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("the pill hides without a balance, from an old server or a failed read", async ({ page }) => {
  await openDesktop(page, { credits });
  const pill = page.locator(".cr-pill");
  await expect(pill).toBeVisible();

  // A server too old to answer.
  await page.evaluate(() => { window.__navigation.respond("credits", null); window.__navigation.emit("reconnected", null); });
  await expect(pill).toHaveCount(0);
  await expect(page.locator("#credits")).toBeHidden();

  await page.evaluate(value => { window.__navigation.respond("credits", value); window.__navigation.emit("reconnected", null); }, credits);
  await expect(pill).toBeVisible();

  // A server with no key, then a failed request.
  await page.evaluate(() => { window.__navigation.respond("credits", { remaining: null, used: null, total: null }); window.__navigation.emit("reconnected", null); });
  await expect(pill).toHaveCount(0);
  await page.evaluate(value => { window.__navigation.respond("credits", value); window.__navigation.rejectWith("credits", "offline"); window.__navigation.emit("reconnected", null); }, credits);
  await expect(pill).toHaveCount(0);
  await expect(page.locator(".derr, .error-banner")).toHaveCount(0);
});

test("a finished turn reads the balance again", async ({ page }) => {
  await openDesktop(page, { credits });
  await expect(page.locator(".cr-pill b")).toHaveText("$622");
  await page.evaluate(() => { window.__navigation.respond("credits", { remaining: 600.2, used: 399.8, total: 1000 }); window.__navigation.emit("sessions-changed", ""); });
  await expect(page.locator(".cr-pill b")).toHaveText("$600", { timeout: 10_000 });
});
