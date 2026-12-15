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
const top = async (target: Locator) => (await target.boundingBox())?.y ?? Number.NaN;

/// Clicks `target` where it is, as a reader does, without scrolling it into view first.
async function clickInPlace(page: Page, target: Locator) {
  const box = await target.boundingBox();
  if (!box) throw new Error("not on screen");
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
}

/// Waits out a fold's transition and the frames after it.
const settle = (page: Page) => page.evaluate(() => new Promise<void>(resolve => setTimeout(() => requestAnimationFrame(() => resolve()), 400)));

test("opening a turn's steps at the end of the chat keeps them where they were", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page, [...earlier(4),
    { role: "user", text: "Tidy my inbox", at: 10, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "thinking", text: "Looking at the inbox. ".repeat(40) }, { kind: "text", html: "<p>Progress so far.</p>" }, { kind: "tool", ...search }, { kind: "text", html: "<p>Done.</p>" }], replies: [], model: "" },
  ]);
  const heading = page.locator("#body .tools .hd[data-turn]").last();
  await expect(heading).toBeVisible();
  await settle(page);
  const [before, scrolled] = [await top(heading), await scrollTop(page)];

  // The chat follows its end, so the opened steps used to push the heading up.
  await clickInPlace(page, heading);
  await expect(heading).toHaveClass(/open/);
  await settle(page);
  expect(await top(heading)).toBe(before);
  expect(await scrollTop(page)).toBe(scrolled);
  // The steps run on below the view, so the chat no longer follows its end.
  await expect(page.locator("#latest")).toBeVisible();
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
  const scrolled = await scrollTop(page);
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
  await page.evaluate(() => Reflect.get(window, "sendChatEvent")({ kind: "text", html: `<pre><code>example</code></pre><p>${"Streaming text. ".repeat(60)}</p>` }));
  const copy = page.locator("#body pre button[data-copy]").last();
  await expect(copy).toBeVisible();
  await settle(page);

  await clickInPlace(page, copy);
  await page.evaluate(() => Reflect.get(window, "sendChatEvent")({ kind: "text", html: `<pre><code>example</code></pre><p>${"Streaming text. ".repeat(400)}</p>` }));
  await settle(page);
  expect(await page.locator("#body").evaluate(body => body.scrollHeight - body.scrollTop - body.clientHeight)).toBeLessThan(2);
  await expect(page.locator("#latest")).toHaveCount(0);
});
