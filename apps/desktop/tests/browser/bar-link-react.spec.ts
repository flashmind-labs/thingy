import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const status = { link: "unlinked", signed_out: false, server: true, live: false, session: null };
async function openBar(page: import("@playwright/test").Page) {
  await openDesktop(page, { status, link_offer: { uri: "thingy://link", code: "ABCD", qr_svg: "<svg></svg>", expires_in: 60 } });
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#bar")).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("bar-shown", "link"));
}
test("join sends the entered code and reports errors", async ({ page }) => {
  await openBar(page);
  await page.getByRole("button", { name: "Have a join code?" }).click();
  await page.locator("#jcode").fill("sample-code");
  await page.evaluate(() => window.__navigation.rejectOnce("join_account"));
  await page.locator("#jcode").press("Enter");
  await expect(page.locator(".note")).toContainText("Requested test failure");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "join_account").map(call => call.args))).toEqual([{ code: "sample-code" }]);
});

test("phone invite expires and can request a replacement", async ({ page }) => {
  await page.clock.install();
  await openDesktop(page, { status: { ...status, link: "linked" }, list_devices: { devices: [{ id: "local", name: "Local", kind: "desktop", primary: true, this_device: true }], server: "answered" }, settings: { name: "Local", version: "1", autostart: false, notice_voice: "off", send_on_pause: false }, invite_phone: { code: "PHONE", qr_svg: "<svg></svg>", expires_in: 2 } });
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#bar")).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("bar-shown", "settings"));
  await page.locator("#invite").click();
  await expect(page.locator(".code.big")).toHaveText("PHONE");
  await page.clock.fastForward("00:03");
  await expect(page.getByRole("button", { name: "New code" })).toBeVisible();
  await page.evaluate(() => window.__navigation.respond("invite_phone", { code: "NEXT", qr_svg: "<svg></svg>", expires_in: 60 }));
  await page.getByRole("button", { name: "New code" }).click();
  await expect(page.locator(".code.big")).toHaveText("NEXT");
});
