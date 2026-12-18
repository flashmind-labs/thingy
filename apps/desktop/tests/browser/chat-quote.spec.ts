import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const history = [
  { role: "user", text: "Explain tides", at: 1, images: [], model: "", thinking: "" },
  { role: "assistant", steps: [{ kind: "text", html: "<p>The moon pulls the sea.</p><p>Twice a day.</p>" }], replies: [], model: "" },
];

async function openChat(page: Page) {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator(".dcoderen.agent")).toContainText("Twice a day.");
}

/// Selects the text of `selector` and leaves focus on the page, as a drag would.
async function select(page: Page, selector: string) {
  await page.evaluate(sel => {
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    const node = document.querySelector(sel);
    if (!node) throw new Error(`missing ${sel}`);
    const range = document.createRange();
    range.selectNodeContents(node);
    const selection = document.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  }, selector);
}

test("Q quotes the selected text into the prompt, and quotes stack", async ({ page }) => {
  await openChat(page);
  const ask = page.locator("#ask"), chip = page.locator("#quoteChip");
  await ask.fill("About this:");

  await select(page, ".dcoderen.agent p:first-of-type");
  await expect(chip).toBeVisible();
  await expect(chip).toHaveText("QuoteQ");
  const box = await chip.boundingBox(), body = await page.locator("#body").boundingBox();
  expect(box && body && box.y >= body.y && box.y + box.height <= body.y + body.height).toBe(true);

  await page.keyboard.press("q");
  await expect(ask).toHaveValue("About this:\n\n> The moon pulls the sea.\n\n");
  await expect(ask).toBeFocused();
  expect(await ask.evaluate(el => el instanceof HTMLTextAreaElement && el.selectionStart === el.value.length)).toBe(true);
  expect(await page.evaluate(() => document.getSelection()?.isCollapsed)).toBe(true);
  await expect(chip).toHaveCount(0);

  await select(page, ".dcoderen.user .said");
  await chip.click();
  await expect(ask).toHaveValue("About this:\n\n> The moon pulls the sea.\n\n> Explain tides\n\n");

  await page.keyboard.press(process.platform === "darwin" ? "Meta+z" : "Control+z");
  await expect(ask).toHaveValue("About this:\n\n> The moon pulls the sea.\n\n");
});

test("Q quotes in the bar's chat too", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: "chat-example" }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  await page.evaluate(() => window.__navigation.emit("bar-shown", "open"));
  await expect(page.locator(".dcoderen.agent")).toContainText("Twice a day.");
  const ask = page.locator("#ask");
  await select(page, ".dcoderen.agent p:last-of-type");
  await expect(page.locator("#quoteChip")).toBeVisible();
  await page.keyboard.press("q");
  await expect(ask).toHaveValue("> Twice a day.\n\n");
  await expect(ask).toBeFocused();
});

test("Q types as usual in the prompt and with modifiers does not quote", async ({ page }) => {
  await openChat(page);
  const ask = page.locator("#ask");
  await select(page, ".dcoderen.agent p:first-of-type");
  await page.keyboard.press("Shift+Q");
  await expect(ask).toHaveValue("");

  await ask.focus();
  await page.keyboard.press("q");
  await expect(ask).toHaveValue("q");
});

test("the chip goes when the chat scrolls or the selection collapses", async ({ page }) => {
  await openChat(page);
  const chip = page.locator("#quoteChip");
  await select(page, ".dcoderen.agent p:first-of-type");
  await expect(chip).toBeVisible();
  await page.locator("#body").evaluate(el => el.dispatchEvent(new Event("scroll")));
  await expect(chip).toHaveCount(0);

  await select(page, ".dcoderen.agent p:last-of-type");
  await expect(chip).toBeVisible();
  await page.evaluate(() => document.getSelection()?.removeAllRanges());
  await expect(chip).toHaveCount(0);
});
