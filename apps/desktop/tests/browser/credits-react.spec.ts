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

test("the popover shows ChatGPT and Google AI usage buttons that open their billing pages", async ({ page }) => {
  await openDesktop(page, {
    credits: {
      remaining: 23.4,
      used: 76.6,
      total: 100,
      chatgpt: {
        connected: true,
        plan: "pro",
        email: "person@example.com",
        tokens_today: 0,
        tokens_week: 0,
        calls_today: 0,
        calls_week: 0,
        usage_url: "https://chatgpt.com/settings/usage",
      },
      google_usage_url: "https://aistudio.google.com/spend",
    },
  });

  await page.locator(".cr-pill").click();
  const pop = page.getByRole("dialog", { name: "Usage and credits" });
  await pop.getByRole("button", { name: "ChatGPT usage" }).click();
  await pop.getByRole("button", { name: "Google AI usage" }).click();
  await expect.poll(() => page.evaluate(() =>
    window.__navigation.calls().filter(c => c.command === "open_url").map(c => c.args),
  )).toEqual([
    { url: "https://chatgpt.com/settings/usage" },
    { url: "https://aistudio.google.com/spend" },
  ]);
});
