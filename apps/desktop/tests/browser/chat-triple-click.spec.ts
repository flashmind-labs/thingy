import { expect, test, type Locator, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };

/// Two turns: the first reply has paragraphs, a list and a quote.
const turns = [
  { role: "user", text: "First question about the inbox\nwith a second line", at: 1, images: [], model: "", thinking: "" },
  { role: "assistant", steps: [{ kind: "text", html: "<p>Opening paragraph of the answer.</p><ul><li>First item</li><li>Second item</li></ul><blockquote><p>A quoted line</p></blockquote><p>Closing paragraph here.</p>" }], replies: [], model: "" },
  { role: "user", text: "Second question", at: 2, images: [], model: "", thinking: "" },
  { role: "assistant", steps: [{ kind: "text", html: "<p>Another answer paragraph.</p>" }], replies: [], model: "" },
];

async function tripleClick(page: Page, target: Locator) {
  const box = await target.boundingBox();
  if (!box) throw new Error("not on screen");
  await page.mouse.click(box.x + 8, box.y + box.height / 2, { clickCount: 3 });
}

const selected = (page: Page) => page.evaluate(() => (getSelection()?.toString() ?? "").trim());

for (const look of ["simple", "full"] as const) {
  test(`a triple click selects only the block clicked, in the ${look} look`, async ({ page }) => {
    const errors = pageErrors(page);
    await openDesktop(page, { status: linked, open_session: turns, session_agents: [], session_files: [], session_sources: [], list_apps: [] }, look);
    await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
    const body = page.locator("#body");
    await expect(body.getByText("Another answer paragraph.")).toBeVisible();

    for (const text of ["Opening paragraph of the answer.", "First item", "A quoted line", "Closing paragraph here.", "Second question"]) {
      await page.evaluate(() => getSelection()?.removeAllRanges());
      await tripleClick(page, body.getByText(text, { exact: true }).first());
      expect.soft(await selected(page), text).toBe(text);
    }

    // Each line of a bubble selects alone; the last stops at the bubble, not in the reply under it.
    const bubble = await body.locator(".dcoderen.user").first().boundingBox();
    if (!bubble) throw new Error("not on screen");
    await page.evaluate(() => getSelection()?.removeAllRanges());
    await page.mouse.click(bubble.x + 16, bubble.y + 14, { clickCount: 3 });
    expect.soft(await selected(page)).toBe("First question about the inbox");
    await page.evaluate(() => getSelection()?.removeAllRanges());
    await page.mouse.click(bubble.x + bubble.width - 4, bubble.y + bubble.height - 4, { clickCount: 3 });
    expect.soft(await selected(page)).toBe("with a second line");
    if (look === "simple") await page.screenshot({ path: process.env.TRIPLE_SHOT ?? "test-results/triple-click.png" });

    // A double click still picks one word.
    const word = await body.getByText("Opening paragraph of the answer.").boundingBox();
    if (!word) throw new Error("not on screen");
    await page.mouse.dblclick(word.x + 8, word.y + word.height / 2);
    expect(await selected(page)).toBe("Opening");

    expect(errors).toEqual([]);
  });
}
