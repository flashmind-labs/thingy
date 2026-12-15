import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const title = "Email sorting and a long follow up about the travel plans for next spring";
const chats = [
  { id: "pinned", title, pinned: true, updated_at: 2 },
  { id: "loose", title: `${title} again`, pinned: false, updated_at: 1 },
];

for (const look of ["simple", "full"] as const) {
  test(`a long chat title ends before the pin in the ${look} look`, async ({ page }) => {
    await openDesktop(page, { status: linked, list_sessions: chats, list_groups: [] }, look);
    for (const name of [title, `${title} again`]) {
      const row = page.locator("#side .cc-chat").filter({ has: page.getByRole("button", { name, exact: true }) });
      await row.hover();
      const pin = row.locator(".pa");
      await expect(pin).toHaveCSS("opacity", "1");
      const text = await row.locator(".tt").boundingBox(), icon = await pin.boundingBox();
      expect(text && icon).toBeTruthy();
      if (!text || !icon) return;
      expect(text.x + text.width).toBeLessThanOrEqual(icon.x);
      expect(await row.locator(".tt").evaluate(el => el.scrollWidth > el.clientWidth && getComputedStyle(el).textOverflow === "ellipsis")).toBe(true);
    }
  });
}
