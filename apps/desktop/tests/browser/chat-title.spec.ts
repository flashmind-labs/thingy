import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("the open chat's title is renamed from the header", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: 1 }] });
  await page.locator("#side .cc-chat").getByRole("button", { name: "Example chat" }).click();
  const title = page.locator("#title .chat-title");
  const input = page.getByRole("textbox", { name: "Chat title" });
  const renames = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "rename_session").map(call => call.args));

  await title.dblclick();
  await input.fill("Dropped");
  await input.press("Escape");
  await expect(title).toHaveText("Example chat");

  await title.press("Enter");
  await input.fill("  ");
  await input.press("Enter");
  expect(await renames()).toEqual([]);

  await title.dblclick();
  await input.fill(" Trip to Madrid ");
  await input.press("Enter");
  await expect(input).toHaveCount(0);
  expect(await renames()).toEqual([{ id: "chat-one", title: "Trip to Madrid" }]);
});
