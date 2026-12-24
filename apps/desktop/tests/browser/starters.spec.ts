import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("a starter shows its whole prompt before a click sends it", async ({ page }) => {
  const prompt = "Plan a weekend hike near the lake.";
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    suggest_prompts: { personal: true, suggestions: [{ title: "Plan a hike", prompt }] },
  });
  const button = page.getByRole("button", { name: "Plan a hike" });
  const sent = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").length);
  const tip = page.getByRole("tooltip");
  await expect(button).toBeVisible();
  await expect(tip).toHaveCount(0);

  // The tip follows a pointer that moves, not one that starts on the button.
  await page.mouse.move(5, 5);
  await button.hover();
  await expect(tip).toContainText(prompt);
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/starter-${test.info().project.name}.png` });
  await page.mouse.move(5, 5);
  await expect(tip).toHaveCount(0);

  await button.click({ button: "right" });
  await expect(tip).toContainText(prompt);
  await page.mouse.move(5, 5);
  await expect(tip).toHaveCount(0);
  expect(await sent()).toBe(0);

  await button.click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().find(call => call.command === "send_prompt")?.args.message)).toBe(prompt);
});
