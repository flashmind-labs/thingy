import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const credits = { remaining: 622.318, used: 377.682, total: 1000 };
const shot = process.env.CREDITS_SCREEN;

test("the header shows what is left of the OpenRouter credits, with cents when opened", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { credits });
  const pill = page.getByRole("button", { name: "OpenRouter credits: $622.32 left" });
  await expect(pill).toHaveText("$622 left");
  await expect(pill.locator(".cr-mk svg")).toHaveCount(1);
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
