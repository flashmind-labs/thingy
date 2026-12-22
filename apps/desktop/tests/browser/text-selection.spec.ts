import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

// The Mac's web view is WebKit, which reads only the prefixed property.
test.use({ browserName: "webkit" });

test("the sidebar's text cannot be selected", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: 1 }] });
  const title = page.locator("#side .cc-chat .tt").first();
  await expect(title).toBeVisible();
  await title.dblclick();
  expect(await page.evaluate(() => getSelection()?.toString() ?? "")).toBe("");
});
