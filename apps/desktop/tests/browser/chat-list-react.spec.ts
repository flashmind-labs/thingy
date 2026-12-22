import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const session = (id: string, updated: number) => ({ id, title: `Chat ${id}`, pinned: false, updated_at: updated });
test("chat rename keeps a draft during refresh and sends it", async ({ page }) => {
  await openDesktop(page, { status: { link: 'linked', signed_out: false, server: true, live: false, session: null }, list_sessions: [session('one', 1)] });
  await page.evaluate(() => window.__navigation.open('chats'));
  const search = page.getByPlaceholder('Search chats');
  await expect(page.getByRole('option', { name: /Chat one/ })).toBeVisible();
  await search.press('Tab');
  await page.getByRole('button', { name: /Rename/ }).click();
  const rename = page.locator('#rename');
  await rename.fill('Updated title');
  await page.evaluate(() => window.__navigation.emit('sessions-changed', null));
  await expect(rename).toHaveValue('Updated title');
  await expect(rename).toBeFocused();
  await rename.press('Enter');
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === 'rename_session' && call.args.title === 'Updated title'))).toBe(true);
});

test("newer search wins over an earlier delayed result", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [], search_sessions: [] });
  await page.evaluate(() => window.__navigation.open("chats"));
  const field = page.getByPlaceholder("Search chats");
  await page.evaluate(() => window.__navigation.holdNext("search_sessions"));
  await field.fill("first");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "search_sessions").length)).toBe(1);
  await page.evaluate(() => window.__navigation.respond("search_sessions", [{ session: { id: "new", title: "New result", pinned: false, updated_at: 2 }, snippet: "" }]));
  await field.fill("second");
  await expect(page.getByRole("option", { name: /New result/ })).toBeVisible();
  await page.evaluate(() => { window.__navigation.respond("search_sessions", [{ session: { id: "old", title: "Old result", pinned: false, updated_at: 1 }, snippet: "" }]); window.__navigation.release("search_sessions"); });
  await expect(page.getByRole("option", { name: /New result/ })).toBeVisible();
  await expect(page.getByRole("option", { name: /Old result/ })).toHaveCount(0);
  await expect(field).toBeFocused();
});
