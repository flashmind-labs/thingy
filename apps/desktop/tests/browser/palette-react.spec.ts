import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("palette search keeps its field and selected result across index refreshes", async ({ page }) => {
  const routine = (id: string, title: string) => ({ kind: "routine", id, title, detail: "Daily", updated_at: null, keys: [title.toLowerCase()] });
  const index = { actions: [], settings: [], chats: [], memories: [], routines: [routine("one", "Example one"), routine("two", "Example two")] };
  await openDesktop(page, { center_palette_index: index, center_find_text: [] });
  await page.getByRole("button", { name: /^Search/ }).click();
  const dialog = page.getByRole("dialog", { name: "Search" }), input = dialog.getByRole("combobox");
  await input.fill("Example");
  const options = dialog.getByRole("option");
  await expect(options).toHaveCount(2);
  await page.keyboard.press("ArrowDown");
  await expect(options.nth(1)).toHaveAttribute("aria-selected", "true");
  await input.evaluate(element => { element.dataset.identity = "kept"; });
  await options.nth(1).evaluate(element => { element.dataset.identity = "kept"; });
  await page.evaluate(() => window.__navigation.emit("palette-changed", null));
  await expect(input).toHaveAttribute("data-identity", "kept");
  await expect(input).toBeFocused();
  await expect(options.nth(1)).toHaveAttribute("data-identity", "kept");
  await expect(options.nth(1)).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole("button", { name: /^Search/ })).toBeFocused();
});

test("palette search shows when each chat was last active", async ({ page }) => {
  const now = Date.now();
  const chat = (id: string, title: string, detail: string, updated_at: number) => ({ kind: "chat", id, title, detail, updated_at, keys: detail ? [] : [title.toLowerCase()] });
  const index = { actions: [], settings: [], chats: [chat("one", "Phone options", "", now - 5 * 60000)], memories: [], routines: [] };
  await openDesktop(page, { center_palette_index: index, center_find_text: [chat("two", "Family tree", "...a phone call with a long excerpt that has to be cut short to leave room for the time at the end of the row...", now - 12 * 60000)] });
  await page.getByRole("button", { name: /^Search/ }).click();
  const dialog = page.getByRole("dialog", { name: "Search" });
  await dialog.getByRole("combobox").fill("phone");
  const options = dialog.getByRole("option");
  await expect(options).toHaveCount(2);
  await expect(options.nth(0).locator(".w")).toHaveText("5 min ago");
  await expect(options.nth(1).locator(".w")).toHaveText("12 min ago");
  await dialog.screenshot({ path: "test-results/palette-chat-time.png" });
});

// Settings of one page share its id; rows that shared a key stayed behind.
test("rows of an earlier query go, and the top hit comes first", async ({ page }) => {
  const entry = (kind: string, id: string, title: string, updated_at: number | null = null) => ({ kind, id, title, detail: "", updated_at, archived: false, keys: [title.toLowerCase()] });
  const settings = ["Launch at login", "Global shortcut", "Language", "Dragging"].map(title => entry("setting", "general", title));
  const index = { actions: [], settings, chats: [entry("chat", "one", "GrapheneOS options", 1)], memories: [entry("memory", "m", "Uses graphene")], routines: [] };
  await openDesktop(page, { center_palette_index: index, center_find_text: [entry("chat", "two", "Boot layer", 2)] });
  await page.getByRole("button", { name: /^Search/ }).click();
  const dialog = page.getByRole("dialog", { name: "Search" }), options = dialog.getByRole("option");
  await dialog.getByRole("combobox").pressSequentially("graphene");
  await expect(options).toHaveCount(3);
  await expect(dialog.locator("h5")).toHaveText(["Top hit", "Chats", "Memories"]);
  await expect(options.first()).toContainText("GrapheneOS options");
  await expect(options.first()).toHaveAttribute("aria-selected", "true");
});
