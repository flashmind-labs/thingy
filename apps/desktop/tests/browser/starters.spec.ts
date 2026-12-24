import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const prompt = "Plan a weekend hike near the lake.";

const open = (page: Page) => openDesktop(page, {
  status: { link: "linked", signed_out: false, server: true, live: false, session: null },
  suggest_prompts: { personal: true, suggestions: [{ title: "Plan a hike", prompt }] },
});
const sent = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.message));
const starter = (page: Page) => page.getByRole("button", { name: "Plan a hike" });
const card = (page: Page) => page.getByRole("dialog", { name: "Suggested prompt" });
const shot = async (page: Page, name: string) => { if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${name}-${test.info().project.name}.png` }); };

test("pointing at a starter shows its whole prompt, and a click sends it", async ({ page }) => {
  const errors = pageErrors(page);
  await open(page);
  const tip = page.getByRole("tooltip");
  await expect(starter(page)).toHaveAttribute("aria-haspopup", "dialog");

  // The tip follows a pointer that moves, not one that starts on the button.
  await page.mouse.move(5, 5);
  await starter(page).hover();
  await expect(tip).toContainText(prompt);
  await shot(page, "peek");
  await page.mouse.move(5, 5);
  await expect(tip).toHaveCount(0);
  expect(await sent(page)).toEqual([]);
  expect(errors).toEqual([]);

  await starter(page).click();
  await expect.poll(() => sent(page)).toEqual([prompt]);
});

test("right click opens a starter's prompt to edit it or send it", async ({ page }) => {
  await open(page);
  await expect(starter(page)).toHaveAttribute("aria-haspopup", "dialog");
  await starter(page).click({ button: "right" });
  await expect(card(page)).toContainText(prompt);
  await shot(page, "card");
  await page.keyboard.press("Escape");
  await expect(card(page)).toHaveCount(0);

  await page.locator("#ask").fill("Bring the dog.");
  await starter(page).click({ button: "right" });
  await card(page).getByRole("button", { name: "Edit" }).click();
  await expect(card(page)).toHaveCount(0);
  await expect(page.locator("#ask")).toHaveValue(`${prompt}\n\nBring the dog.`);
  await expect(page.locator("#ask")).toBeFocused();
  // The card hands focus back as it goes; the message box keeps it.
  await page.waitForTimeout(300);
  await expect(page.locator("#ask")).toBeFocused();
  expect(await sent(page)).toEqual([]);

  await starter(page).click({ button: "right" });
  await card(page).getByRole("button", { name: "Send" }).click();
  await expect.poll(() => sent(page)).toEqual([prompt]);
});

test.describe("on a phone", () => {
  test.use({ hasTouch: true, isMobile: true, viewport: { width: 400, height: 860 }, userAgent: "Mozilla/5.0 (Linux; Android 16) AppleWebKit/537.36 Chrome/145.0.0.0 Mobile Safari/537.36" });

  test("a long press opens a starter's prompt and sends nothing, and a tap sends it", async ({ page }) => {
    await open(page);
    await expect(starter(page)).toHaveAttribute("aria-haspopup", "dialog");
    const box = await starter(page).boundingBox();
    if (!box) throw new Error("the starter is not drawn");
    const finger = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    const touch = await page.context().newCDPSession(page);
    await touch.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [finger] });
    await expect(card(page)).toContainText(prompt);
    await page.waitForTimeout(400);
    await touch.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await page.waitForTimeout(300);
    await expect(card(page)).toBeVisible();
    await shot(page, "phone");
    expect(await sent(page)).toEqual([]);

    await card(page).getByRole("button", { name: "Edit" }).tap();
    await expect(page.locator("#ask")).toHaveValue(prompt);

    await starter(page).tap();
    await expect.poll(() => sent(page)).toEqual([prompt]);
  });
});
