import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const LINE = "The printer sprays ink onto a belt and dries it. ";

function earlier(count: number) {
  return Array.from({ length: count }, (_, i) => [
    { role: "user", text: `Question ${i + 1}`, at: i + 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html: `<p>${"A long answer. ".repeat(120)}</p>` }], replies: [], model: "" },
  ]).flat();
}

/// Opens a chat that scrolls and sends a prompt whose run's events `window.sendChatEvent` gives.
async function openRun(page: Page) {
  await openDesktop(page, { status: linked, open_session: earlier(4), session_agents: [], session_files: [], session_sources: [], list_apps: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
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
  await page.locator("#ask").fill("How does it work?");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "sendChatEvent"))).toBe("function");
}

const send = (page: Page, event: unknown) => page.evaluate(value => Reflect.get(window, "sendChatEvent")(value), event);

/// The reply's length and the log's scroll in each frame while `bursts` pieces of `size` lines arrive, `wait` ms apart.
function watchBursts(page: Page, bursts: number, size: number, wait: number) {
  return page.evaluate(({ line, bursts, size, wait }) => new Promise<{ length: number; top: number; gap: number }[]>(resolve => {
    const body = document.querySelector<HTMLElement>("#body")!, seen: { length: number; top: number; gap: number }[] = [];
    const from = performance.now(), until = from + bursts * wait + 700;
    let sent = 0;
    const frame = () => {
      const texts = body.querySelectorAll(".dreplytext"), now = performance.now();
      seen.push({ length: texts[texts.length - 1]?.textContent?.length ?? 0, top: body.scrollTop, gap: body.scrollHeight - body.scrollTop - body.clientHeight });
      if (now > until && sent === bursts) { resolve(seen); return; }
      if (sent < bursts && now >= from + sent * wait) {
        sent++;
        Reflect.get(window, "sendChatEvent")({ kind: "text", segment: 1, html: `<p>${line.repeat(size * sent)}</p>` });
      }
      requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
  }), { line: LINE, bursts, size, wait });
}

const steps = (values: number[]) => values.slice(1).map((value, index) => value - values[index]!).filter(step => step !== 0);

test("a reply that arrives in bursts types evenly and the chat glides after it", async ({ page }) => {
  const errors = pageErrors(page);
  await openRun(page);
  await send(page, { kind: "text", segment: 0, html: "<p>Here.</p>" });
  await page.waitForTimeout(500);
  const start = await page.locator("#body .dreplytext").last().evaluate(el => el.textContent!.length);
  const seen = await watchBursts(page, 8, 4, 200);
  const typed = steps(seen.map(at => at.length).filter(length => length > start)), scrolled = steps(seen.map(at => at.top));

  // Drawn as they came, eight bursts would move the text and the log in eight of all the
  // frames. A slow machine draws fewer frames, so the share of them counts.
  expect(typed.length / seen.length).toBeGreaterThan(.4);
  expect(scrolled.length / seen.length).toBeGreaterThan(.3);
  expect(Math.min(...scrolled)).toBeGreaterThan(0);
  await expect.poll(() => page.locator("#body .dreplytext").last().evaluate(el => el.textContent!.length)).toBe(LINE.length * 32);
  await expect.poll(() => page.locator("#body").evaluate(body => body.scrollHeight - body.scrollTop - body.clientHeight)).toBeLessThan(2);
  expect(errors).toEqual([]);
});

test("the end of a finished reply types on, and the chat ends at its end", async ({ page }) => {
  await openRun(page);
  await send(page, { kind: "text", segment: 0, html: `<p>${LINE.repeat(4)}</p>` });
  await send(page, { kind: "finished", status: "completed" });
  const reply = page.locator("#body .dreplytext").last();
  expect((await reply.textContent())!.length).toBeLessThan(LINE.length * 4);
  await expect(reply).toHaveText(LINE.repeat(4).trim());
  await expect.poll(() => page.locator("#body").evaluate(body => body.scrollHeight - body.scrollTop - body.clientHeight)).toBeLessThan(2);
});

test("text before a step shows whole once the step comes", async ({ page }) => {
  await openRun(page);
  await send(page, { kind: "text", segment: 0, html: `<p>${LINE.repeat(4)}</p>` });
  await send(page, { kind: "tool_started", call_id: "a", name: "web_search", description: "Search the web", parent: null });
  expect((await page.locator("#body .dreplytext").last().textContent())!.length).toBe(LINE.length * 4);
});

test("scrolling up while the chat glides stops it", async ({ page }) => {
  await openRun(page);
  const body = page.locator("#body");
  await body.hover();
  await send(page, { kind: "text", segment: 0, html: `<p>${LINE.repeat(12)}</p>` });
  await page.mouse.wheel(0, -300);
  await expect(page.locator("#latest")).toBeVisible();
  await page.waitForTimeout(200);
  const top = await body.evaluate(el => el.scrollTop);
  await send(page, { kind: "text", segment: 0, html: `<p>${LINE.repeat(30)}</p>` });
  await page.waitForTimeout(500);
  expect(await body.evaluate(el => el.scrollTop)).toBe(top);
});

test("with Reduce motion a reply shows as it comes, at the end", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await openRun(page);
  await send(page, { kind: "text", segment: 0, html: "<p>Here.</p>" });
  await page.waitForTimeout(300);
  const seen = await watchBursts(page, 4, 4, 150);
  expect(steps(seen.map(at => at.length)).length).toBeLessThanOrEqual(5);
  expect(seen.at(-1)!.gap).toBeLessThan(2);
});

test("a step fades in as it comes, and not again when its chat is shown again", async ({ page }) => {
  await openRun(page);
  await page.evaluate(() => {
    const faded: string[] = [], animate = Element.prototype.animate;
    Reflect.set(window, "faded", faded);
    Element.prototype.animate = function (...args) { faded.push(this.getAttribute("class") ?? ""); return animate.apply(this, args); };
  });
  const faded = () => page.evaluate(() => (Reflect.get(window, "faded") as string[]).filter(name => name.includes("tool row step")).length);
  await send(page, { kind: "tool_started", call_id: "a", name: "web_search", description: "Search the web", parent: null });
  await expect(page.locator("#body .tool.row.step")).toHaveCount(1);
  expect(await faded()).toBe(1);

  await page.evaluate(() => window.__navigation.open({ chat: { session: "other-chat" } }));
  await expect(page.locator("#body .tool.row.step")).toHaveCount(0);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#body .tool.row.step")).toHaveCount(1);
  expect(await faded()).toBe(1);
});

/// How many characters still fade in, over all the highlights of new text.
const fading = (page: Page) => page.evaluate(() => [...CSS.highlights].filter(([name]) => name.startsWith("reply-new-"))
  .flatMap(([, ranges]) => [...ranges]).reduce((sum, range) => sum + (range instanceof Range ? range.toString().length : 0), 0));

test("the words of a reply fade in, and end in their full color", async ({ page }) => {
  await openRun(page);
  await send(page, { kind: "text", segment: 0, html: `<p>${LINE.repeat(4)}</p>` });
  await expect.poll(() => fading(page)).toBeGreaterThan(0);
  await expect(page.locator("#body .dreplytext").last()).toHaveText(LINE.repeat(4).trim());
  await expect.poll(() => fading(page)).toBe(0);
});

test("with Reduce motion the words of a reply do not fade", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await openRun(page);
  await send(page, { kind: "text", segment: 0, html: `<p>${LINE.repeat(4)}</p>` });
  await expect(page.locator("#body .dreplytext").last()).toHaveText(LINE.repeat(4).trim());
  expect(await fading(page)).toBe(0);
});
