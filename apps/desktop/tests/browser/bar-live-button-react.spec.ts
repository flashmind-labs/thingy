import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

async function openBar(page: import("@playwright/test").Page, live: boolean) {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#bar")).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("bar-shown", "open"));
}

test("the bar has no Live button where live mode cannot start", async ({ page }) => {
  await openBar(page, false);
  await expect(page.locator("#ask")).toBeVisible();
  await expect(page.locator("#liveToggle")).toHaveCount(0);
});
