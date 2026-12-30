import { expect, test } from "@playwright/test";
import { openDesktop, startReply } from "./harness.ts";

test("streamed replies retain selection and host identity until selection clears", async ({ page }) => {
  await openDesktop(page, { open_session: [], session_agents: [], session_files: [], session_sources: [] });
  const send = await startReply(page, 'Explain');
  await send({ kind: 'text', segment: 0, html: '<p>First reply</p>' });
  const reply = page.locator('.dcoderen.agent');
  await expect(reply).toContainText('First reply');
  await reply.evaluate(el => {
    el.setAttribute('data-identity', 'kept');
    const range = document.createRange();
    range.selectNodeContents(el.querySelector('p')!);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  });
  await send({ kind: 'text', segment: 0, html: '<p>Updated reply</p>' });
  await page.evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
  await expect(reply).toContainText('First reply');
  expect(await page.evaluate(() => window.getSelection()?.toString())).toBe('First reply');
  await page.evaluate(() => window.getSelection()?.removeAllRanges());
  await expect(reply).toContainText('Updated reply');
  await expect(reply).toHaveAttribute('data-identity', 'kept');
});

test("approval cards remain stable during refresh and clean up on answer", async ({ page }) => {
  const user = { role: "user", text: "Please proceed", at: 1, images: [], model: "", thinking: "" };
  const approval = { role: "approval", query_id: "query-1", app: "Example app", action: "Update item", fields: [{ label: "Item", value: "Example" }] };
  await openDesktop(page, { open_session: [user, approval], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const card = page.locator(".dcard");
  await expect(card).toContainText("Update item?");
  await expect(card).toContainText("Example");
  await card.evaluate(el => Reflect.set(window, "oldApproval", el));
  const reads = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").length);
  await page.evaluate(() => window.__navigation.emit("sessions-changed", "chat-example"));
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").length)).toBeGreaterThan(reads);
  expect(await card.evaluate(el => el === Reflect.get(window, "oldApproval"))).toBe(true);
  const current = page.locator(".dcard");
  await current.evaluate(el => Reflect.set(window, "answeredApproval", el));
  await current.getByRole("button", { name: /^Allow in this chat/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "answer_approval").map(call => [call.args.queryId, call.args.decision]))).toEqual([["query-1", "session"]]);
  await expect.poll(() => page.evaluate(() => { const old = Reflect.get(window, "answeredApproval"); return old instanceof HTMLElement && !old.isConnected; })).toBe(true);
});

test("a table in a reply copies as a Markdown table, whole or in part", async ({ page }) => {
  const html = `<p>Two <strong>companies</strong>:</p><table><thead><tr><th>Ticker</th><th align="right">Models</th></tr></thead><tbody>
<tr><td><strong>AAA</strong></td><td align="right">One | Two</td></tr>
<tr><td><strong>BBB</strong></td><td align="right">Three</td></tr></tbody></table><p>Both are examples.</p>`;
  const history = [{ role: "user", text: "Explain", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html }], replies: [], model: "" }];
  await openDesktop(page, { open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (value: string) => { Reflect.set(window, "copiedText", value); } } }));

  const head = "| Ticker | Models |\n| --- | --: |", first = "| **AAA** | One \\| Two |", second = "| **BBB** | Three |";
  const button = page.locator('.dreplyacts [data-act="copyReply"]');
  await button.click();
  await expect(button).toContainText("Copied");
  expect.soft(await page.evaluate(() => Reflect.get(window, "copiedText"))).toBe(`Two **companies**:\n\n${head}\n${first}\n${second}\n\nBoth are examples.`);

  /// What a copy gives with the text selected from the start of `from` to the end of `to`.
  const copied = (from: string, to: string) => page.locator(".dreplytext").evaluate((reply, [from, to]) => {
    const texts: Text[] = [], walker = document.createTreeWalker(reply, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) texts.push(walker.currentNode as Text);
    const start = texts.find(text => text.data === from)!, end = texts.find(text => text.data === to)!;
    window.getSelection()!.setBaseAndExtent(start, 0, end, end.length);
    const event = new ClipboardEvent("copy", { bubbles: true, cancelable: true, clipboardData: new DataTransfer() });
    reply.dispatchEvent(event);
    return event.clipboardData!.getData("text/plain");
  }, [from, to] as const);

  expect.soft(await copied("Ticker", "Three")).toBe(`${head}\n${first}\n${second}`);
  expect.soft(await copied("BBB", "Three")).toBe(`${head}\n${second}`);
  expect.soft(await copied("One | Two", "Three")).toBe(`${head}\n|  | One \\| Two |\n${second}`);
  expect.soft(await copied("BBB", "Both are examples.")).toBe(`${head}\n${second}\n\nBoth are examples.`);
  expect.soft(await copied("Three", "Three")).toBe("Three");
});

test("turning a reply's page leaves the reply where it is on screen", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("thingy.reading", "pages"));
  const html = [20, 40, 1, 40, 1].map((paragraphs, index) => `<h2>Part ${index + 1}</h2>${`<p>${"Text. ".repeat(20)}</p>`.repeat(paragraphs)}`).join("");
  const user = { role: "user", text: "Teach me", at: 1, images: [], model: "", thinking: "" };
  await openDesktop(page, { open_session: [user, { role: "assistant", steps: [{ kind: "text", html }], replies: [], model: "" }], session_agents: [], session_files: [], session_sources: [] }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await page.getByRole("button", { name: "Pages", exact: true }).click();
  const body = page.locator("#body"), heading = page.locator("#body h2:visible");
  await expect(heading).toHaveText(["Part 1"]);
  const top = () => heading.evaluate(el => Math.round(el.getBoundingClientRect().top - el.closest("#body")!.getBoundingClientRect().top));
  // What follows the turn, a resize or a click let go of, has had its frames.
  const settled = async () => { await page.evaluate(() => new Promise<void>(done => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(() => done()))))); return top(); };
  const turn = async (way: "Next" | "Previous", to: string) => {
    await page.getByRole("group", { name: "Pages of this reply" }).getByRole("button", { name: way }).click();
    await expect(heading).toHaveText([to]);
    return settled();
  };

  // The reply's top is in view, below the top of the chat.
  await body.evaluate(el => { el.scrollTop = 0; });
  const start = await settled();
  for (const to of ["Part 2", "Part 3", "Part 4", "Part 5"]) expect.soft(await turn("Next", to), to).toBe(start);
  expect.soft(await turn("Previous", "Part 4")).toBe(start);

  // Read down a long page, the next one starts at the top of the chat, and so does a short one.
  await body.evaluate(el => { el.scrollTop = 900; });
  const pinned = await turn("Next", "Part 5");
  expect(pinned).toBeGreaterThanOrEqual(0);
  expect(pinned).toBeLessThan(80);
  expect(await turn("Previous", "Part 4")).toBe(pinned);

  // A message sent after a short page leaves none of its room behind.
  await turn("Next", "Part 5");
  await expect(page.locator("#body [data-room]")).toHaveCount(1);
  await page.locator("#ask").fill("Thanks");
  await page.locator("#ask").press("Enter");
  await expect(page.locator("#body [data-room]")).toHaveCount(0);
});
