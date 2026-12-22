import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("a personalized starter sends the full suggested prompt", async ({ page }) => {
  const prompt = "Plan a weekend hike near the lake.";
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    suggest_prompts: { personal: true, suggestions: [{ title: "Plan a hike", prompt }] },
  });
  const button = page.getByRole("button", { name: "Plan a hike" });
  await expect(button).toHaveAttribute("title", prompt);
  await button.click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().find(call => call.command === "send_prompt")?.args.message)).toBe(prompt);
});
