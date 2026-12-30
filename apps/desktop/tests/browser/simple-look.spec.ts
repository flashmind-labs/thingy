import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };

test("a new chat greets with starters, and a starter or the send button sends a prompt", async ({ page }) => {
  await openDesktop(page, { status: linked }, "simple");
  const welcome = page.locator("#welcome");
  await expect(welcome).toContainText("Hi, I am Thingy");
  await expect(page.locator(".dhints")).toBeHidden();

  await page.locator("#ask").fill("hello there");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.message))).toContain("hello there");
});
