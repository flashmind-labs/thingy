import { expect, test } from "@playwright/test";
import { openDesktop, startReply } from "./harness.ts";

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

test("the prompt goes from the greeting to the page's end with the first message, and keeps one row", async ({ page }) => {
  await openDesktop(page, { status: linked, ...models }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: null } }));
  const prompt = page.locator(".dinput.dgrow"), ask = page.locator("#ask");
  await expect(page.locator(".dwelcome")).toBeVisible();
  await expect(page.locator(".dmodel-pill")).toBeVisible();
  const greeted = await prompt.boundingBox();
  await ask.fill("one\ntwo\nthree");
  const tall = await prompt.boundingBox();
  await ask.fill("one");
  expect(await prompt.boundingBox()).toEqual(greeted);
  await startReply(page, "Which way to Porto?");
  await expect.poll(async () => { const box = await prompt.boundingBox(); return box ? 900 - box.y - box.height : null; }).toBeLessThan(80);
  if (!greeted || !tall) throw new Error("the prompt is not drawn");

  expect(greeted.y).toBeLessThan(600);
  expect(tall.height).toBeGreaterThan(greeted.height + 40);
});

test("in Classic a bot's chat takes the bot's color, and the rest of the window keeps Thingy's", async ({ page }) => {
  const chat = (id: string, title: string, bot_id: string | null) => ({ id, title, pinned: false, archived: false, unread: true, bot_id, updated_at: Date.now() });
  await openDesktop(page, {
    status: linked, session_agents: [], session_files: [], session_sources: [],
    list_bots: [{ id: "bot-a", name: "Scout", description: "", instructions: "", avatar_color: "sky", enabled: true }],
    list_sessions: [chat("plain", "Tax questions", null), chat("open", "Rent by district", "bot-a"), chat("long", "Two rooms near the park with a balcony and a view", "bot-a")],
    open_session: [
      { role: "user", text: "Anything new?", at: 1, images: [], model: "", thinking: "" },
      { role: "assistant", steps: [{ kind: "text", html: '<p>See <a href="https://example.test">the list</a>.</p>' }], replies: [], model: "", cut_short: false, stopped: null },
    ],
  }, "simple");
  await page.evaluate(() => { document.documentElement.dataset.skin = "classic"; });
  const link = page.locator(".dreplytext a"), side = page.locator("#side");
  const dot = (title: string) => side.locator(".cc-chat", { hasText: title }).locator(".open").evaluate(row => getComputedStyle(row, "::before").backgroundColor);
  const coral = "rgb(238, 125, 109)", sky = "rgb(106, 169, 232)";

  await page.evaluate(() => window.__navigation.open({ chat: { session: "open" } }));
  await expect(link).toHaveCSS("color", sky);
  expect(await dot("Two rooms")).toBe(sky);
  expect(await dot("Tax questions")).toBe(coral);
  // A long title is cut inside the sidebar, and the bot's row keeps its controls.
  const edge = await side.evaluate(el => el.getBoundingClientRect().right);
  for (const part of [side.locator(".cc-bot-twist"), side.locator(".cc-bot-chat").first(), side.locator(".cc-bot-chat").last()]) {
    expect(await part.evaluate(el => el.getBoundingClientRect().right)).toBeLessThanOrEqual(edge);
  }

  await page.evaluate(() => window.__navigation.open({ chat: { session: "plain" } }));
  await expect(link).toHaveCSS("color", coral);
});
