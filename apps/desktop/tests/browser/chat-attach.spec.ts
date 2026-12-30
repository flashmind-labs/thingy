import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors, PHONE } from "./harness.ts";

const responses = {
  session_agents: [], session_files: [], session_sources: [], send_prompt: { at: 2 },
  status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: Date.now() }],
  open_session: [{ role: "user", text: "Hello", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: "<p>Hi.</p>" }], replies: [], model: "" }],
};
const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");

async function openChat(page: Page) {
  await openDesktop(page, responses, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-one" } }));
  await expect(page.locator(".dreplytext").first()).toBeVisible();
}
const plus = (page: Page) => page.getByRole("button", { name: "Attach" });
const choose = async (page: Page, item: string) => { await plus(page).click(); await page.getByRole("menuitem", { name: item }).click(); };
const sent = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args));

/// Draws a line across the paper, from `from` to `to` as parts of its size.
async function line(page: Page, from: [number, number] = [.2, .3], to: [number, number] = [.8, .6]) {
  const box = await page.locator(".dw-paper").boundingBox();
  if (!box) throw new Error("No paper");
  await page.mouse.move(box.x + box.width * from[0], box.y + box.height * from[1]);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * to[0], box.y + box.height * to[1], { steps: 12 });
  await page.mouse.up();
}

test("the + picks files and pictures on a computer", { tag: "@webkit" }, async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page);
  await expect(page.locator(".dinput .davatar")).toHaveCount(0);
  await plus(page).click();
  await expect(page.getByRole("menuitem")).toHaveText(["Files…", "Draw"]);
  // Above the button, and the button closes it again.
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/menu.png` });
  const menu = await page.locator(".cc-menu").boundingBox(), button = await plus(page).boundingBox();
  expect(menu && button && menu.y + menu.height <= button.y).toBe(true);
  await plus(page).click();
  await expect(page.locator(".cc-menu")).toHaveCount(0);

  const chooser = page.waitForEvent("filechooser");
  await choose(page, "Files…");
  expect((await chooser).isMultiple()).toBe(true);
  await (await chooser).setFiles([{ name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("Hello") }, { name: "dot.png", mimeType: "image/png", buffer: PNG }]);
  await expect(page.locator(".dachip .nm")).toHaveText("notes.txt");
  await expect(page.locator(".dthumb")).toHaveCount(1);

  await page.locator("#ask").fill("Look at these");
  await page.locator("#sendAsk").click();
  await expect.poll(async () => (await sent(page)).length).toBe(1);
  expect((await sent(page))[0]).toMatchObject({ message: "Look at these", files: [{ name: "notes.txt", mime: "text/plain", data: Buffer.from("Hello").toString("base64") }], images: [expect.stringMatching(/^data:image\/jpeg;base64,/)] });
  expect(errors).toEqual([]);
});

test("a drawing waits in the message, and a closed page keeps it", async ({ page }) => {
  await openChat(page);
  await choose(page, "Draw");
  await line(page);
  await page.keyboard.press("Escape");
  await expect(page.locator(".dw-sheet")).toHaveCount(0);

  await choose(page, "Draw");
  await expect(page.locator(".dw-hint")).toHaveCount(0);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.locator(".dw-hint")).toBeVisible();
  await page.getByRole("button", { name: "Redo" }).click();
  await page.getByRole("button", { name: "Add to message" }).click();
  await expect(page.locator(".dthumb")).toHaveCount(1);
  expect(await sent(page)).toEqual([]);
});

test.describe("on a phone", () => {
  test.use(PHONE);

  test("photos, files and a drawing that fills the screen", async ({ page }) => {
    await openChat(page);
    await plus(page).tap();
    await expect(page.getByRole("menuitem")).toHaveText(["Photos", "Files", "Draw"]);
    const chooser = page.waitForEvent("filechooser");
    await page.getByRole("menuitem", { name: "Photos" }).tap();
    // Without access to the pictures, the system's picker still has them.
    await expect(page.locator(".ph-note")).toBeVisible();
    await page.getByRole("button", { name: "Albums" }).tap();
    const picked = (await chooser).element();
    expect([await picked.getAttribute("accept"), await picked.getAttribute("capture")]).toEqual(["image/*", null]);
    await (await chooser).setFiles({ name: "dot.png", mimeType: "image/png", buffer: PNG });
    await expect(page.locator(".dthumb")).toHaveCount(1);

    await plus(page).tap();
    await expect(page.getByRole("menuitem")).toHaveCount(3);
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/menu-a-phone.png` });
    await page.getByRole("menuitem", { name: "Draw" }).tap();
    const sheet = page.locator(".dw-sheet"), box = await sheet.boundingBox();
    expect(box).toMatchObject({ x: 0, y: 0, width: PHONE.viewport.width, height: PHONE.viewport.height });
    for (const button of await sheet.getByRole("button").all()) {
      const at = await button.boundingBox();
      expect(at && at.x >= 0 && at.x + at.width <= PHONE.viewport.width && at.width >= 32 && at.height >= 32).toBe(true);
    }
    await line(page);
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/draw-a-phone.png` });

    // Folding the phone keeps the whole drawing on the paper.
    await page.setViewportSize({ width: 360, height: 700 });
    await expect(sheet).toHaveCSS("width", "360px");
    await page.goBack();
    await expect(sheet).toHaveCount(0);
    await expect(page.locator(".dreplytext").first()).toBeVisible();
  });
});


