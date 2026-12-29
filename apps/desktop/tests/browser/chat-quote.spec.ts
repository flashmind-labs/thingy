import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const history = [
  { role: "user", text: "Explain tides", at: 1, images: [], model: "", thinking: "" },
  { role: "assistant", steps: [{ kind: "text", html: "<p>The moon pulls the sea.</p><p>Twice a day.</p>" }], replies: [], model: "" },
];

async function openChat(page: Page, responses: Record<string, unknown> = {}, turns: unknown[] = history) {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: turns, session_agents: [], session_files: [], session_sources: [], list_sessions: [{ id: "chat-example", title: "How tides work", pinned: false, updated_at: 1, archived: false, unread: false }], ...responses });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator(".dcoderen.agent").first()).toBeVisible();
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
  const box = await chip.boundingBox(), body = await page.locator("#body").boundingBox();
  expect(box && body && box.y >= body.y && box.y + box.height <= body.y + body.height).toBe(true);

  await page.keyboard.press("q");
  await expect(ask).toHaveValue("About this:\n\n> The moon pulls the sea.\n\n");
  await expect(ask).toBeFocused();
  expect(await ask.evaluate(el => el instanceof HTMLTextAreaElement && el.selectionStart === el.value.length)).toBe(true);
  expect(await page.evaluate(() => document.getSelection()?.isCollapsed)).toBe(true);
  await expect(chip).toHaveCount(0);

  await select(page, ".dcoderen.user .said");
  await chip.getByRole("button", { name: "Quote" }).click();
  await expect(ask).toHaveValue("About this:\n\n> The moon pulls the sea.\n\n> Explain tides\n\n");

  await page.keyboard.press(process.platform === "darwin" ? "Meta+z" : "Control+z");
  await expect(ask).toHaveValue("About this:\n\n> The moon pulls the sea.\n\n");
});

const mark = (id: string, text: string, at = 1, start = 0) => ({ id, session_id: "chat-example", title: "How tides work", at, start, text, markdown: `**${text}**`, created_at: Date.UTC(2026, 0, 1) });
/// The words painted as marked, and those lit.
const painted = (page: Page, name = "chat-marked") => page.evaluate(key => [...CSS.highlights.get(key) ?? []].map(range => range instanceof Range ? range.toString() : "").join("|"), name);
const sent = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);

test("H marks the selected text, across blocks and formatting, and takes the mark off again", async ({ page }) => {
  const html = "<h3>Two <em>bulges</em></h3>\n<p>The <strong>moon</strong> pulls <code>harder</code> here.</p>\n<ul><li>First</li><li>Second</li></ul>";
  await openChat(page, { list_highlights: [], add_highlight: mark("kept", "Two bulges\nThe moon pulls harder here.\nFirstSecond") }, [history[0], { ...history[1], steps: [{ kind: "text", html }] }]);
  const chip = page.locator("#quoteChip"), marked = "Two |bulges|The |moon| pulls |harder| here.|First|Second";

  await select(page, ".dcoderen.agent .dreplytext");
  await expect(chip.getByRole("button", { name: "Highlight" })).toHaveAttribute("title", "Highlight (H)");
  await page.keyboard.press("h");
  await expect.poll(() => painted(page)).toBe(marked);
  await expect(page.locator("#ask")).toHaveValue("");
  const [{ highlight }] = await sent(page, "add_highlight") as { highlight: { at: number; session_id: string; markdown: string } }[];
  expect(highlight).toMatchObject({ at: 1, session_id: "chat-example" });
  expect(highlight.markdown).toContain("The **moon** pulls `harder` here.");
  await expect(page.getByRole("button", { name: "Highlights, 1 in this chat" })).toBeVisible();

  // Words inside a mark offer to take it off, and so does a click on it.
  await select(page, ".dcoderen.agent strong");
  await expect(chip.getByRole("button", { name: "Remove highlight" })).toBeVisible();
  await page.evaluate(() => document.getSelection()?.removeAllRanges());
  await page.locator(".dcoderen.agent strong").click();
  await expect(chip.getByRole("button")).toHaveCount(1);
  await page.keyboard.press("h");
  await expect.poll(() => painted(page)).toBe("");
  expect(await sent(page, "remove_highlight")).toEqual([{ id: "kept" }]);
  await expect(chip).toHaveCount(0);
});

test("a mark over others takes their place, and one the server refuses goes", async ({ page }) => {
  await openChat(page, { list_highlights: [mark("old", "pulls")], add_highlight: mark("new", "The moon pulls the sea.") });
  await expect.poll(() => painted(page)).toBe("pulls");
  await select(page, ".dcoderen.agent p:first-of-type");
  await page.keyboard.press("h");
  await expect.poll(() => painted(page)).toBe("The moon pulls the sea.");
  await expect.poll(() => sent(page, "remove_highlight")).toEqual([{ id: "old" }]);

  await page.evaluate(() => window.__navigation.rejectWith("add_highlight", "No connection"));
  await select(page, ".dcoderen.agent p:last-of-type");
  await page.keyboard.press("h");
  await expect(page.getByText("Could not highlight the text")).toBeVisible();
  await expect.poll(() => painted(page)).toBe("The moon pulls the sea.");
});

test("part of a table or a code block keeps what it is", async ({ page }) => {
  const html = "<table><tbody><tr><td>Spring</td><td>Full moon</td></tr><tr><td>Neap</td><td>Half</td></tr></tbody></table><pre><code>a ** b\nc * d</code></pre>";
  await openChat(page, { list_highlights: [], add_highlight: mark("kept", "x") }, [history[0], { ...history[1], steps: [{ kind: "text", html }] }]);
  for (const selector of [".dreplytext tbody", ".dreplytext pre code"]) {
    await select(page, selector);
    await page.keyboard.press("h");
  }
  await expect.poll(async () => (await sent(page, "add_highlight")).map(args => (args as { highlight: { markdown: string } }).highlight.markdown))
    .toEqual(["Spring · Full moon\n\nNeap · Half", "````\na ** b\nc * d\n````"]);
});

test("a server without highlights offers only Quote", async ({ page }) => {
  await openChat(page);
  await select(page, ".dcoderen.agent p:first-of-type");
  await expect(page.locator("#quoteChip").getByRole("button")).toHaveCount(1);
  await expect(page.getByRole("button", { name: "Highlights" })).toHaveCount(0);
});

test("the Highlights page lists every mark, and one opens at its words in a long chat", async ({ page }) => {
  const turns = Array.from({ length: 40 }, (_, i) => [
    { role: "user", text: `Question ${i}`, at: i + 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html: `<p>${"Some words. ".repeat(80)}</p><p>Answer number ${i}.</p>` }], replies: [], model: "" },
  ]).flat();
  await openChat(page, { list_highlights: [mark("far", "Answer number 2.", 3), mark("other", "Elsewhere")], prompt_markup: "<p>An <strong>answer</strong></p>" }, turns);
  await page.getByRole("button", { name: "Highlights, 2 in this chat" }).click();
  const rows = page.getByRole("list", { name: "Highlights" }).getByRole("listitem");
  await expect(rows).toHaveCount(2);
  await expect(rows.first().locator("strong")).toHaveText("answer");
  await expect(rows.first()).toContainText("How tides work");

  await rows.first().getByRole("button", { name: /^Open in How tides work/ }).click();
  await expect.poll(() => painted(page, "chat-marked-lit")).toBe("Answer number 2.");
  await expect(page.getByText("Answer number 2.", { exact: true })).toBeInViewport();
});

test("copying from a reply does not escape underscores or flatten code blocks", async ({ page }) => {
  const html = "<p>Set APP_EMAIL and <code>APP_TOKEN</code> in <strong>.env</strong>.</p><pre><code>APP_EMAIL=a\n  APP_TOKEN=b</code></pre>";
  await openChat(page, {}, [history[0], { ...history[1], steps: [{ kind: "text", html }] }]);

  const copySelected = async (selector: string) => {
    await select(page, selector);
    return page.evaluate(() => {
      const data = new DataTransfer();
      document.dispatchEvent(new ClipboardEvent("copy", { clipboardData: data, bubbles: true, cancelable: true }));
      return data.getData("text/plain");
    });
  };

  expect(await copySelected(".dcoderen.agent p")).toBe("Set APP_EMAIL and `APP_TOKEN` in **.env**.");
  expect(await copySelected(".dcoderen.agent p code")).toBe("APP_TOKEN");
  expect(await copySelected(".dcoderen.agent pre code")).toBe("APP_EMAIL=a\n  APP_TOKEN=b");
});
