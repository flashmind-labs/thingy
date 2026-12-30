import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const KEY = "ab".repeat(32);
const ADDRESS = `iroh:${"3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29"}`;
const fresh = { status: { link: "unlinked", signed_out: false, server: true, live: false, session: null, needs_address: true }, assistant: { address: null, source: null, key: KEY } };
const called = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);

test("a wrong address says so and calls nothing; what the server refuses shows too", async ({ page }) => {
  await openDesktop(page, fresh, "simple");
  const connect = page.getByRole("dialog", { name: "Hi, I am Thingy" });
  const field = connect.getByLabel("Server address");
  await expect(connect.getByRole("button", { name: "Connect", exact: true })).toBeDisabled();

  await field.fill("iroh:not-an-address");
  await connect.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(connect.getByRole("alert")).toContainText("That is not an assistant's address");
  expect(await called(page, "connect_assistant")).toEqual([]);

  // Typing again clears it.
  await field.fill(ADDRESS);
  await expect(connect.getByRole("alert")).toHaveText("");
  await page.evaluate(() => window.__navigation.rejectOnce("connect_assistant"));
  await field.press("Enter");
  await expect(connect.getByRole("alert")).toContainText("Requested test failure");
  await expect(connect).toBeVisible();
});

test("a good address connects and goes to the chat", async ({ page }) => {
  await openDesktop(page, fresh, "simple");
  const connect = page.getByRole("dialog", { name: "Hi, I am Thingy" });
  await connect.getByLabel("Server address").fill(`thingy://assistant?address=${ADDRESS}`);
  await connect.getByRole("button", { name: "Connect", exact: true }).click();

  await expect.poll(() => called(page, "connect_assistant")).toEqual([{ address: ADDRESS }]);
  await expect(connect).toHaveCount(0);
  // Nothing is left to set up but the shortcut, which leads to the chat.
  await page.getByRole("dialog", { name: "Call Thingy from anywhere" }).getByRole("button", { name: "Start chatting" }).click();
  await expect(page.locator("#welcome")).toContainText("All set");
  await expect(page.locator("#ask")).toBeVisible();
});
