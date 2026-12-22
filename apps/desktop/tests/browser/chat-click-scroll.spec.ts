import { expect, test, type Locator, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const search = { name: "web_search", label: "Search mail", success: true, route: null, file: null, images: [], products: null, cards: null, chart: null };

/// Earlier turns long enough that the chat scrolls.
function earlier(count: number, from = 0) {
  return Array.from({ length: count }, (_, i) => [
    { role: "user", text: `Question ${from + i + 1}`, at: from + i + 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html: `<p>${"A long answer. ".repeat(120)}</p>` }], replies: [], model: "" },
  ]).flat();
}

/// A card on eight emails: the first page's three rows, the last page's two.
function moveCard() {
  const emails = Array.from({ length: 8 }, (_, i) => [
    { label: "Subject", value: `Receipt ${i + 1}`, item: i + 1 },
    { label: "From", value: `sender${i + 1}@example.com`, item: i + 1 },
  ]).flat();
  return { role: "approval", query_id: "move-8", app: "Fastmail", action: "update email", fields: [{ label: "Folder", value: "Inbox/Receipts", item: null }, ...emails] };
}

async function openChat(page: Page, turns: unknown[]) {
  await openDesktop(page, { status: linked, open_session: turns, session_agents: [], session_files: [], session_sources: [], list_apps: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
}

const scrollTop = (page: Page) => page.locator("#body").evaluate(body => body.scrollTop);
const gap = (page: Page) => page.locator("#body").evaluate(body => body.scrollHeight - body.scrollTop - body.clientHeight);
const top = async (target: Locator) => (await target.boundingBox())?.y ?? Number.NaN;

/// Clicks `target` where it is, as a reader does, without scrolling it into view first.
async function clickInPlace(page: Page, target: Locator) {
  const box = await target.boundingBox();
  if (!box) throw new Error("not on screen");
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
}

/// Waits out a fold's transition and the frames after it.
const settle = (page: Page) => page.evaluate(() => new Promise<void>(resolve => setTimeout(() => requestAnimationFrame(() => resolve()), 400)));

/// A finished turn whose steps and long thought fold under one line, last in the chat.
function workedTurn() {
  return [
    { role: "user", text: "Tidy my inbox", at: 10, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html: "<p>Progress so far.</p>" }, ...["Search mail", "Read mail", "Search folders", "Read receipts"].map(label => ({ kind: "tool", ...search, label })), { kind: "thinking", text: "Looking at the inbox. ".repeat(40) }, { kind: "text", html: "<p>Done.</p>" }], replies: [], model: "" },
  ];
}

test("opening a turn's steps at the end of the chat follows them down to the end", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page, [...earlier(4), ...workedTurn()]);
  const heading = page.locator("#body .tools .hd[data-turn]").last();
  await expect(heading).toBeVisible();
  await settle(page);
  const [before, scrolled] = [await top(heading), await scrollTop(page)];
  expect(await gap(page)).toBeLessThan(2);

  // Where the chat is each frame after the click.
  const frames = page.evaluate(() => new Promise<number[]>(resolve => {
    const seen: number[] = [], until = performance.now() + 700;
    const sample = () => { seen.push(document.querySelector("#body")?.scrollTop ?? 0); if (performance.now() < until) requestAnimationFrame(sample); else resolve(seen); };
    requestAnimationFrame(sample);
  }));
  await clickInPlace(page, heading);
  await expect(heading).toHaveClass(/open/);
  const seen = await frames;
  await expect.poll(() => gap(page)).toBeLessThan(2);
  // It scrolls there over several frames rather than jumping, and never up
  // past where it was; the steps settling can take back some of the end.
  const peak = seen.indexOf(Math.max(...seen));
  expect(new Set(seen.slice(0, peak).filter(at => at > scrolled)).size).toBeGreaterThan(1);
  expect(Math.min(...seen)).toBeGreaterThanOrEqual(scrolled);
  expect(await top(heading)).toBeLessThan(before);
  await expect(page.locator("#latest")).toHaveCount(0);

  // A thought opened at the end is followed too.
  const thought = page.locator("#body button[data-thought]").last();
  await clickInPlace(page, thought);
  await expect(thought).toHaveAttribute("aria-expanded", "true");
  await settle(page);
  await expect.poll(() => gap(page)).toBeLessThan(2);
  await expect(page.locator("#latest")).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("opening a turn's steps after scrolling up leaves the view where it was", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page, [...earlier(4), ...workedTurn(), ...earlier(2, 20)]);
  const heading = page.locator("#body .tools .hd[data-turn]").last();
  await heading.evaluate(button => { const body = button.closest(".dbody"); if (body) body.scrollTop += button.getBoundingClientRect().top - 400; });
  await settle(page);
  await expect(page.locator("#latest")).toBeVisible();
  const [before, scrolled] = [await top(heading), await scrollTop(page)];

  await clickInPlace(page, heading);
  await expect(heading).toHaveClass(/open/);
  await settle(page);
  expect(await top(heading)).toBe(before);
  expect(await scrollTop(page)).toBe(scrolled);
  expect(errors).toEqual([]);
});

for (const where of ["end", "middle"] as const) test(`paging a card's items at the ${where} of the chat keeps the pager still`, async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page, [...earlier(4), moveCard(), ...where === "middle" ? earlier(3, 20) : []]);
  const pager = page.locator(".dcard .dpager");
  const next = pager.getByRole("button", { name: "Next items" });
  await expect(pager).toContainText("1-3 of 8");
  if (where === "middle") await next.evaluate(button => { const body = button.closest(".dbody"); if (body) body.scrollTop += button.getBoundingClientRect().top - 400; });
  await settle(page);
  const before = await top(next);

  await clickInPlace(page, next);
  await expect(pager).toContainText("4-6 of 8");
  await settle(page);
  expect(await top(next)).toBe(before);
  // The last page has fewer rows: the rows above the pager shrink.
  await clickInPlace(page, next);
  await expect(pager).toContainText("7-8 of 8");
  await settle(page);
  expect(await top(next)).toBe(before);
  // And back: they grow again.
  await clickInPlace(page, pager.getByRole("button", { name: "Previous items" }));
  await expect(pager).toContainText("4-6 of 8");
  await settle(page);
  expect(await top(next)).toBe(before);
  expect(errors).toEqual([]);
});

test("a click that changes nothing leaves the chat where it was", async ({ page }) => {
  await openChat(page, [...earlier(3), { role: "user", text: "Show code", at: 10, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: "<pre><code>example</code></pre>" }, { kind: "text", html: `<p>${"More text. ".repeat(200)}</p>` }], replies: [], model: "" }]);
  const copy = page.locator("#body pre button[data-copy]").last();
  await copy.evaluate(button => { const body = button.closest(".dbody"); if (body) body.scrollTop += button.getBoundingClientRect().top - 300; });
  await settle(page);
  const [before, scrolled] = [await top(copy), await scrollTop(page)];
  await clickInPlace(page, copy);
  await settle(page);
  expect(await top(copy)).toBe(before);
  expect(await scrollTop(page)).toBe(scrolled);
});

test("scrolling right after a click is not undone", async ({ page }) => {
  await openChat(page, [...earlier(4), { role: "user", text: "Show code", at: 10, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: "<pre><code>example</code></pre>" }], replies: [], model: "" }]);
  const copy = page.locator("#body pre button[data-copy]").last();
  await expect(copy).toBeVisible();
  await settle(page);
  const end = await scrollTop(page);
  await clickInPlace(page, copy);
  await page.mouse.wheel(0, -300);
  await expect.poll(() => scrollTop(page)).toBeLessThan(end);
  // WebKit animates the wheel: wait for it to come to rest.
  let scrolled = Number.NaN;
  await expect.poll(async () => { const was = scrolled; scrolled = await scrollTop(page); return scrolled === was; }, { intervals: [100] }).toBe(true);
  await settle(page);
  expect(await scrollTop(page)).toBe(scrolled);
  await expect(page.locator("#latest")).toBeVisible();
});

test("a click at the end of a reply still arriving keeps following it", async ({ page }) => {
  await openChat(page, earlier(4));
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "sendChatEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(command, args);
    };
  });
  await page.locator("#ask").fill("Show code");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "sendChatEvent"))).toBe("function");
  await page.evaluate(() => Reflect.get(window, "sendChatEvent")({ kind: "text", segment: 0, html: `<pre><code>example</code></pre><p>${"Streaming text. ".repeat(60)}</p>` }));
  const copy = page.locator("#body pre button[data-copy]").last();
  await expect(copy).toBeVisible();
  await settle(page);

  await clickInPlace(page, copy);
  await page.evaluate(() => Reflect.get(window, "sendChatEvent")({ kind: "text", segment: 0, html: `<pre><code>example</code></pre><p>${"Streaming text. ".repeat(400)}</p>` }));
  await settle(page);
  expect(await page.locator("#body").evaluate(body => body.scrollHeight - body.scrollTop - body.clientHeight)).toBeLessThan(2);
  await expect(page.locator("#latest")).toHaveCount(0);
});

const asked = (text: string) => ({ role: "user", text, at: 10, images: [], model: "", thinking: "" });
const answered = (steps: unknown[], replies: string[] = []) => ({ role: "assistant", steps, replies, model: "" });

/// Hands the channel of the next `command` to `window.sendChatEvent`, leaving the call open.
async function captureChannel(page: Page, command: string) {
  await page.evaluate(name => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(called: string, args?: Record<string, unknown>) => {
      if (called === name && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "sendChatEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(called, args);
    };
  }, command);
}

const atEnd: { name: string; turns: unknown[]; target: (page: Page) => Locator }[] = [
  { name: "Copy", turns: [asked("Show code"), answered([{ kind: "text", html: "<pre><code>example</code></pre>" }])], target: page => page.locator("#body pre button[data-copy]").last() },
  { name: "a suggested reply", turns: [asked("Explain"), answered([{ kind: "text", html: "<p>Answer</p>" }], ["Tell me more", "Show an example"])], target: page => page.getByRole("button", { name: "Tell me more" }) },
  { name: "a file", turns: [asked("Make a file"), answered([{ kind: "tool", ...search, name: "send_file", label: "Send file", file: { id: "result-1", name: "result.txt", mime: "text/plain", size: 6 } }, { kind: "text", html: "<p>Done.</p>" }])], target: page => page.locator("#body .dfile").last() },
  { name: "a link", turns: [asked("Find it"), answered([{ kind: "text", html: "<p>See <a href=\"https://example.com\">example</a>.</p>" }])], target: page => page.locator("#body a[href='https://example.com']") },
];

for (const { name, turns, target } of atEnd) test(`clicking ${name} at the end of a followed chat keeps it at its end`, async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page, [...earlier(4), ...turns]);
  await page.evaluate(() => window.__navigation.hold("send_prompt"));
  await expect(target(page)).toBeVisible();
  await settle(page);
  expect(await gap(page)).toBeLessThan(2);

  await clickInPlace(page, target(page));
  await settle(page);
  expect(await gap(page)).toBeLessThan(2);
  await expect(page.locator("#latest")).toHaveCount(0);
  expect(errors).toEqual([]);
});

// WebKit pulled the log up as the card's buttons went, and the scroll that
// came once the card was redrawn read as the reader's.
test("allowing a card at the end of the chat keeps following the reply after it", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page, [...earlier(4), asked("Send it"), { role: "approval", query_id: "send-1", app: "Fastmail", action: "send email", fields: [{ label: "To", value: "sam@example.com", item: null }, { label: "Subject", value: "Hello", item: null }] }]);
  await captureChannel(page, "answer_approval");
  const allow = page.locator(".dcard button[data-d='allow']");
  await expect(allow).toBeVisible();
  await settle(page);
  expect(await gap(page)).toBeLessThan(2);

  await clickInPlace(page, allow);
  await expect(allow).toHaveCount(0);
  await settle(page);
  expect(await gap(page)).toBeLessThan(2);
  await expect(page.locator("#latest")).toHaveCount(0);

  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "sendChatEvent"))).toBe("function");
  await page.evaluate(() => Reflect.get(window, "sendChatEvent")({ kind: "started", run_id: "run-1" }));
  await page.evaluate(() => Reflect.get(window, "sendChatEvent")({ kind: "text", segment: 0, html: `<p>${"Sent. ".repeat(300)}</p>` }));
  await settle(page);
  expect(await gap(page)).toBeLessThan(2);
  await expect(page.locator("#latest")).toHaveCount(0);
  expect(errors).toEqual([]);
});

// The Mac app's WebKit can lay a reply out while its old text is gone and the
// new one is not in yet, which pulls the log up to the reply's start. No test
// browser does so by itself, so the write here lays it out empty.
test("a reader inside a reply still arriving stays where they scrolled", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page, earlier(4));
  await captureChannel(page, "send_prompt");
  await page.locator("#ask").fill("Plan a trip");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "sendChatEvent"))).toBe("function");
  const arrive = (rows: number) => page.evaluate(html => Reflect.get(window, "sendChatEvent")({ kind: "text", segment: 0, html }), `<table><tbody>${"<tr><td>Row</td></tr>".repeat(rows)}</tbody></table>`);
  await arrive(100);
  await settle(page);

  await page.evaluate(() => {
    const native = Object.getOwnPropertyDescriptor(Element.prototype, "innerHTML");
    const write = native?.set;
    if (!native || !write) throw new Error("no innerHTML to wrap");
    Object.defineProperty(Element.prototype, "innerHTML", { ...native, set(this: Element, html: string) {
      if (this.classList.contains("dreplytext")) { write.call(this, ""); void document.querySelector("#body")?.scrollTop; }
      write.call(this, html);
    } });
  });
  await page.locator("#body").evaluate(body => { body.scrollTop -= 900; });
  await expect(page.locator("#latest")).toBeVisible();
  const scrolled = await scrollTop(page);

  for (const rows of [101, 102, 103]) {
    await arrive(rows);
    await expect(page.locator("#body table").last().locator("tr")).toHaveCount(rows);
    await settle(page);
    expect(await scrollTop(page)).toBe(scrolled);
  }
  await expect(page.locator("#latest")).toBeVisible();

  // Back at the end, the log follows the reply again.
  await page.locator("#latest").click();
  await arrive(140);
  await settle(page);
  expect(await gap(page)).toBeLessThan(2);
  expect(errors).toEqual([]);
});
