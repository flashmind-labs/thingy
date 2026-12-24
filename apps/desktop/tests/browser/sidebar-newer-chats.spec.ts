import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const chats = Array.from({ length: 30 }, (_, index) => ({
  id: `00000000-0000-4000-8000-${String(index).padStart(12, "0")}`,
  title: `Chat ${index}`,
  created_at: "2026-12-24T10:00:00Z",
  updated_at: "2026-12-24T10:00:00Z",
}));

for (const { name, width } of [{ name: "desktop", width: 1280 }, { name: "phone", width: 412 }]) {
  test(`Newer chats stays clear of the Chats header on ${name}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await openDesktop(page, { list_sessions: chats });
    if (name === "phone") await page.locator(".cc-menu-btn").first().click();
    const list = page.locator(".cc-chat-scroll");
    await list.evaluate(node => { node.scrollTop = 200; });
    const button = page.getByRole("button", { name: "Scroll to latest chats" });
    await expect(button).toBeVisible();

    const covered = await button.evaluate(node => {
      const own = node.getBoundingClientRect();
      const parts = [...node.closest(".cc-grp")?.querySelectorAll("h3 .cc-acts, h3 .cc-acts button") ?? []];
      const title = document.createRange();
      const heading = node.closest(".cc-grp")?.querySelector("h3");
      if (heading?.firstChild) title.selectNode(heading.firstChild);
      const rects = [title, ...parts].map(part => part.getBoundingClientRect()).filter(rect => rect.width > 0);
      return { parts: rects.length, hit: rects.filter(rect =>
        rect.left < own.right && own.left < rect.right && rect.top < own.bottom && own.top < rect.bottom).length };
    });
    expect(covered).toEqual({ parts: 4, hit: 0 });
  });
}
