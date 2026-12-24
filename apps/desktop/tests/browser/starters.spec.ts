import { expect, test, type Locator, type Page } from "@playwright/test";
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
  await expect(starter(page)).toHaveAttribute("aria-haspopup", "menu");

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

test("right click offers to send a starter or edit it first", async ({ page }) => {
  await open(page);
  await expect(starter(page)).toHaveAttribute("aria-haspopup", "menu");
  await page.locator("#ask").fill("Bring the dog.");
  await starter(page).click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: "Send", exact: true })).toBeVisible();
  await shot(page, "menu");
  await page.getByRole("menuitem", { name: "Edit before sending" }).click();
  await expect(page.locator("#ask")).toHaveValue(`${prompt}\n\nBring the dog.`);
  await expect(page.locator("#ask")).toBeFocused();
  expect(await sent(page)).toEqual([]);

  await starter(page).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Send", exact: true }).click();
  await expect.poll(() => sent(page)).toEqual([prompt]);
});

test.describe("on a phone", () => {
  test.use({ hasTouch: true, isMobile: true, viewport: { width: 400, height: 860 }, userAgent: "Mozilla/5.0 (Linux; Android 16) AppleWebKit/537.36 Chrome/145.0.0.0 Mobile Safari/537.36" });

  const center = async (target: Locator) => {
    const box = await target.boundingBox();
    if (!box) throw new Error("the target is not drawn");
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  };
  const finger = async (page: Page) => {
    const touch = await page.context().newCDPSession(page);
    const send = (type: "touchStart" | "touchMove" | "touchEnd", touchPoints: { x: number; y: number }[]) => touch.send("Input.dispatchTouchEvent", { type, touchPoints });
    return { down: (at: { x: number; y: number }) => send("touchStart", [at]), move: (at: { x: number; y: number }) => send("touchMove", [at]), up: () => send("touchEnd", []) };
  };
  const hold = async (page: Page, target: Locator, ms: number) => {
    const touch = await finger(page);
    await touch.down(await center(target));
    await page.waitForTimeout(ms);
    await touch.up();
  };

  // Lifting right after the sheet opens lands a click where it now is.
  for (const ms of [480, 900]) test(`a ${ms} ms hold opens the prompt and sends nothing`, async ({ page }) => {
    await open(page);
    await expect(starter(page)).toHaveAttribute("aria-haspopup", "dialog");
    await hold(page, starter(page), ms);
    await page.waitForTimeout(500);
    await expect(card(page)).toContainText(prompt);
    await shot(page, "phone");
    expect(await sent(page)).toEqual([]);

    await card(page).getByRole("button", { name: "Edit" }).tap();
    await expect(card(page)).toHaveCount(0);
    await expect(page.locator("#ask")).toHaveValue(prompt);
    await expect(page.locator("#ask")).toBeFocused();

    await starter(page).tap();
    await expect.poll(() => sent(page)).toEqual([prompt]);
  });

  test("a drag down, a tap outside and going back each dismiss the prompt", async ({ page }) => {
    await open(page);
    await expect(starter(page)).toHaveAttribute("aria-haspopup", "dialog");
    const show = async () => { await hold(page, starter(page), 600); await expect(card(page)).toBeVisible(); await page.waitForTimeout(400); };

    await show();
    const touch = await finger(page), from = await center(card(page).getByText(prompt));
    await touch.down(from);
    for (let step = 1; step <= 8; step++) await touch.move({ x: from.x, y: from.y + step * 16 });
    await touch.up();
    await expect(card(page)).toHaveCount(0);

    await show();
    await page.touchscreen.tap(200, 60);
    await expect(card(page)).toHaveCount(0);

    await show();
    await page.goBack();
    await expect(card(page)).toHaveCount(0);
    expect(await sent(page)).toEqual([]);
  });

  test("no text of the start screen or the prompt can be selected", async ({ page }) => {
    await open(page);
    await expect(starter(page)).toHaveAttribute("aria-haspopup", "dialog");
    const selection = () => page.evaluate(() => getSelection()?.toString() ?? "");
    await hold(page, page.locator(".dwelcome h1"), 900);
    expect(await selection()).toBe("");
    await hold(page, starter(page), 900);
    await hold(page, card(page).getByText(prompt), 900);
    expect(await selection()).toBe("");
    for (const target of [page.locator(".dwelcome h1"), page.locator(".dwelcome > p"), card(page).getByText(prompt), card(page).getByRole("heading")])
      expect(await target.evaluate(el => getComputedStyle(el).userSelect)).toBe("none");
  });
});
