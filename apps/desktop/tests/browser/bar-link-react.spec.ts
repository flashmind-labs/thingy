import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const status = { link: "unlinked", signed_out: false, server: true, live: false, session: null };
async function openBar(page: import("@playwright/test").Page) {
  await openDesktop(page, { status, link_offer: { uri: "thingy://link", code: "ABCD", qr_svg: "<svg></svg>", expires_in: 60 } });
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#bar")).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("bar-shown", "link"));
}
test("link view expires without replacing a later screen", async ({ page }) => {
  await page.clock.install();
  await openBar(page);
  await expect(page.getByText("Waiting for phone…")).toBeVisible();
  await page.getByRole("button", { name: "Have a join code?" }).click();
  await expect(page.locator("#jcode")).toBeFocused();
  await page.clock.fastForward("01:01");
  await expect(page.getByText("Join an account")).toBeVisible();
});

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

test("switching to another React bar page cancels the link countdown", async ({ page }) => {
  await page.clock.install();
  await openBar(page);
  await expect(page.getByText("Waiting for phone…")).toBeVisible();
  await page.evaluate(() => { window.__navigation.respond("status", { ...{ link: "linked", signed_out: false, server: true, live: false, session: null } }); window.__navigation.respond("list_skills", []); window.__navigation.emit("bar-shown", "skills"); });
  await expect(page.getByText("No skills yet.")).toBeVisible();
  await page.clock.fastForward("01:01");
  await expect(page.getByText("No skills yet.")).toBeVisible();
  await expect(page.getByText("Code expired")).toHaveCount(0);
});

test("synchronous screen replacement remounts a detached account page", async ({ page }) => {
  await openBar(page);
  await expect(page.getByText("Waiting for phone…")).toBeVisible();
  await page.evaluate(() => { document.querySelector("#bar")?.replaceChildren(); window.__navigation.emit("link-state", "revoked"); });
  await expect(page.getByText("This computer was removed")).toBeVisible();
  await page.evaluate(() => { window.__navigation.respond("status", { link: "unlinked", signed_out: false, server: true, live: false, session: null }); window.__navigation.emit("bar-shown", "link"); });
  await expect(page.getByText("Waiting for phone…")).toBeVisible();
});

test("the sidebar opens the pairing QR code directly", async ({ page }) => {
  await openDesktop(page, { invite_phone: { code: "PHONE", qr_svg: "<svg></svg>", expires_in: 60 } });
  await page.getByText("Link a device", { exact: true }).click();
  await expect(page.locator("#iqr svg")).toBeAttached();
  await expect(page.getByText("PHONE", { exact: true })).toBeVisible();
});
