import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const chats = [{ id: "a", title: "Plan the trip", pinned: true, updated_at: 2 }, { id: "b", title: "Weekly email", pinned: false, updated_at: 1 }];

for (const detail of ["simple", "full"] as const) {
  test(`the collapsed sidebar is a slim rail of same-size icons (${detail})`, async ({ page }) => {
    await openDesktop(page, { list_sessions: chats }, detail);
    const side = page.locator("#side");
    await expect(side.getByRole("button", { name: "Weekly email" })).toBeVisible();

    await side.getByRole("button", { name: "Collapse sidebar" }).click();
    await expect(side.getByRole("button", { name: "Expand sidebar" })).toHaveAttribute("aria-expanded", "false");
    expect((await side.boundingBox())?.width).toBe(52);

    // The chats are in the open sidebar only.
    await expect(side.getByRole("button", { name: "Weekly email" })).toBeHidden();
    await expect(side.getByRole("button", { name: "Plan the trip" })).toBeHidden();

    const names = ["Expand sidebar", "New chat", "Search", "Memories", "Routines", "Skills", "Apps", "Settings"];
    for (const name of names) {
      const box = await side.getByRole("button", { name, exact: true }).boundingBox();
      expect([Math.round(box!.width), Math.round(box!.height)], name).toEqual([32, 32]);
    }

    // The pages and Settings sit at the bottom, below New chat and Search.
    const search = await side.getByRole("button", { name: "Search" }).boundingBox(), memories = await side.getByRole("button", { name: "Memories" }).boundingBox();
    expect(memories!.y - search!.y).toBeGreaterThan(200);

    await side.getByRole("button", { name: "Search" }).hover();
    await expect(page.getByRole("tooltip")).toHaveText(/^Search(⌘K|Ctrl\+K)$/);
    await side.getByRole("button", { name: "Apps" }).hover();
    await expect(page.getByRole("tooltip")).toHaveText("Apps");

    await side.getByRole("button", { name: "Expand sidebar" }).click();
    await expect(side.getByRole("button", { name: "Weekly email" })).toBeVisible();
    // Labels show in the open sidebar, so only its toggle has a tip there.
    await side.getByRole("button", { name: "Apps" }).hover();
    await expect(page.getByRole("tooltip")).toBeHidden();
    await side.getByRole("button", { name: "Collapse sidebar" }).hover();
    await expect(page.getByRole("tooltip")).toHaveText(/^Collapse sidebar(⌘\\|Ctrl\+\\)$/);
  });
}

test("Command-backslash collapses and expands the sidebar", async ({ page }, info) => {
  const keys = info.project.name === "Windows" ? "Control+Backslash" : "Meta+Backslash";
  await openDesktop(page, { list_sessions: chats });
  const side = page.locator("#side");
  await expect(side.getByRole("button", { name: "Weekly email" })).toBeVisible();
  await page.keyboard.press(keys);
  await expect(side.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
  await page.keyboard.press(keys);
  await expect(side.getByRole("button", { name: "Collapse sidebar" })).toBeVisible();
  await expect(side.getByRole("button", { name: "Weekly email" })).toBeVisible();
});
