import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const model = { model: "vendor/example", default: "vendor/example", picked: false, thinking: null, default_thinking: null };
const models = {
  owner_models: { can_change: true, chat: model, voice: model, suggested: [], jobs: [] },
  owner_model_choices: { models: [{ id: "vendor/example", name: "Vendor: Example", context_length: 1000, input_price: 1, output_price: 1, images: false, audio: false, suggested: true, first_token_ms: 1, reasoning: true }] },
};

test("a new chat's prompt sits between the greeting and the starters", async ({ page }) => {
  await openDesktop(page, { status: linked, suggest_prompts: { personal: true, suggestions: [{ title: "Plan a hike", prompt: "Plan a hike" }] } }, "simple");
  // The starters draw again once their prompt view has loaded.
  await expect(page.locator(".dstarters [aria-haspopup]")).toHaveCount(4);
  const greeting = await page.locator(".dwelcome h1").boundingBox();
  const prompt = await page.locator(".dinput.dgrow").boundingBox();
  const starter = await page.getByRole("button", { name: "Plan a hike" }).boundingBox();
  if (!greeting || !prompt || !starter) throw new Error("the new chat page is not drawn");

  expect(greeting.y + greeting.height).toBeLessThan(prompt.y);
  expect(prompt.y + prompt.height).toBeLessThan(starter.y);
  expect(Math.abs(greeting.x + greeting.width / 2 - (prompt.x + prompt.width / 2))).toBeLessThan(2);
});

test("the model menu opens over the page, not over the sidebar", async ({ page }) => {
  await openDesktop(page, { status: linked, ...models }, "simple");
  await page.evaluate(() => { document.documentElement.dataset.skin = "classic-light"; });
  await page.locator(".dmodel-pill").click();
  await expect(page.locator(".dmodel-pick")).toBeVisible();
  // Solid, so the page does not show through it.
  await expect(page.locator(".dmodel-pick")).toHaveCSS("background-color", "rgb(255, 255, 255)");
  await expect.poll(async () => {
    const menu = await page.locator(".dmodel-pick").boundingBox(), side = await page.locator("#side").boundingBox();
    return menu !== null && side !== null && menu.x >= side.x + side.width;
  }).toBe(true);
});

test("a page with its own heading does not repeat its title above it", async ({ page }) => {
  await openDesktop(page, { status: linked, list_crons: [], list_grants: [] });
  await page.evaluate(() => window.__navigation.open("routines"));
  await expect(page.locator("#pane-box .dhead b")).toHaveText("Routines");
  await expect(page.locator("#title")).toBeHidden();
  await page.evaluate(() => window.__navigation.open("memories"));
  await expect(page.locator("#title")).toBeVisible();
});
