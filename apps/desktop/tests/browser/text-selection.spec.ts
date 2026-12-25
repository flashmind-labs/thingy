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

test.describe("the web view's own menu", () => {
  const agents = {
    phone: "Mozilla/5.0 (Linux; Android 17; Phone) AppleWebKit/537.36 Chrome/145.0.0.0 Mobile Safari/537.36",
    mac: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15",
  };

  for (const [name, userAgent] of Object.entries(agents)) {
    test.describe(name, () => {
      test.use({ userAgent });

      test("opens only over a phone's selectable text, which it copies", async ({ page }) => {
        await openDesktop(page);
        const opens = (select: string) => page.evaluate(select => {
          const text = document.createElement("p");
          text.style.setProperty("-webkit-user-select", select);
          document.body.append(text);
          return text.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
        }, select);

        expect(await opens("text")).toBe(name === "phone");
        expect(await opens("none")).toBe(false);
      });
    });
  }
});
