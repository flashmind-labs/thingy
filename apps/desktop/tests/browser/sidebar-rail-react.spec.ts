import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const chats = [{ id: "a", title: "Plan the trip", pinned: true, updated_at: 2 }, { id: "b", title: "Weekly email", pinned: false, updated_at: 1 }];

test("Command-backslash collapses and expands the sidebar", async ({ page }, info) => {
  const keys = info.project.name === "Windows" ? "Control+Backslash" : "Meta+Backslash";
  await openDesktop(page, { list_sessions: chats });
  const side = page.locator("#side");
  await expect(side.getByRole("button", { name: "Weekly email" })).toBeVisible();
  await page.keyboard.press(keys);
  await expect(side.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
  // The rail keeps the chats and names the one under the pointer.
  await side.getByRole("button", { name: "Weekly email" }).hover();
  await expect(page.getByRole("tooltip")).toHaveText("Weekly email");
  await expect(side.locator(".cc-initial").last()).toHaveText("W");
  await expect(side.locator(".cc-chat .tt").first()).toBeHidden();
  await page.keyboard.press(keys);
  await expect(side.getByRole("button", { name: "Collapse sidebar" })).toBeVisible();
  await expect(side.getByRole("button", { name: "Weekly email" })).toBeVisible();
});
