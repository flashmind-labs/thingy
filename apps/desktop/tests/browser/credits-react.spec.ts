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

test("the header shows ElevenLabs characters left with icons and ChatGPT plan info in the popover", async ({ page }) => {
  const combined = {
    remaining: 23.4,
    used: 76.6,
    total: 100,
    elevenlabs: {
      used: 66_300,
      limit: 100_000,
      resets_at: Math.floor(Date.now() / 1000) + 5 * 86_400,
      tier: "creator",
    },
    chatgpt: {
      connected: true,
      plan: "pro",
      email: "person@example.com",
      tokens_today: 4200,
      tokens_week: 18_500,
      calls_today: 3,
      calls_week: 12,
      usage_url: "https://chatgpt.com/settings/usage",
    },
  };
  await openDesktop(page, { credits: combined });
  await page.evaluate(() => {
    window.__navigation.respond("usage_details", {
      account: { today: 1.25, week: 4.5, month: 12, total: 50 },
      chat: null,
      background: null,
      last_reply: null,
      served_by: [],
      background_served_by: [],
      served_last_day: [],
    });
  });
  const pill = page.locator(".cr-pill");
  await expect(pill).toContainText("$23 left");
  await expect(pill).toContainText("33.7K left");
  await expect(pill.locator(".cr-mk svg")).toHaveCount(2);

  await pill.click();
  const pop = page.getByRole("dialog", { name: "Usage and credits" });
  await expect(pop).toContainText("ElevenLabs · Creator");
  await expect(pop).toContainText("66% used");
  await expect(pop).not.toContainText("OpenAI does not share");
  await expect(pop).not.toContainText("4.2k tokens");
  await expect(pop.locator(".cr-sec")).toBeVisible();
  expect(await pop.locator(":scope > *").evaluateAll(els => els.map(el => el.className))).toEqual([
    "cr-card",
    "cr-card",
    "cr-acts",
    "cr-sec",
  ]);
  await pop.getByRole("button", { name: "ChatGPT usage" }).click();
  await expect.poll(() => page.evaluate(() =>
    window.__navigation.calls().filter(c => c.command === "open_url").map(c => c.args),
  )).toEqual([{ url: "https://chatgpt.com/settings/usage" }]);
});
