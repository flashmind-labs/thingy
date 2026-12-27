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

const asked = (text: string) => ({ role: "user", text, at: 10, images: [], model: "", thinking: "" });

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
  await expect.poll(() => gap(page)).toBeLessThan(2);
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
  await expect(page.locator("#body table").last().locator("tr")).toHaveCount(140);
  await expect.poll(() => gap(page)).toBeLessThan(2);
  expect(errors).toEqual([]);
});

/// A reply with two pictures that take a moment to arrive, `lines` paragraphs after them.
const pictured = (lines: number) => `<p>How it works.</p><p><img src="https://pictures.example/one.svg" alt="One"></p><p><img src="https://pictures.example/two.svg" alt="Two"></p>${"<p>It sprays ink onto a belt.</p>".repeat(lines)}`;

async function slowPictures(page: Page, wait: number) {
  await page.route("https://pictures.example/**", async route => {
    await new Promise(resolve => setTimeout(resolve, wait));
    await route.fulfill({ contentType: "image/svg+xml", headers: { "cache-control": "max-age=3600" }, body: '<svg xmlns="http://www.w3.org/2000/svg" width="800" height="450"><rect width="800" height="450" fill="teal"/></svg>' });
  });
}

/// Every picture drawn, and the frames after it.
async function picturesDrawn(page: Page) {
  await expect.poll(() => page.locator("#body .reply img, #body img").evaluateAll(all => all.length > 0 && all.every(img => img instanceof HTMLImageElement && img.complete && img.naturalWidth > 0))).toBe(true);
  await settle(page);
}

test("a chat whose pictures arrive late opens at its end", async ({ page }) => {
  await slowPictures(page, 300);
  await openChat(page, [...earlier(4), asked("How does it work?"), { role: "assistant", steps: [{ kind: "text", html: pictured(3) }], replies: [], model: "" }]);
  await picturesDrawn(page);
  expect(await gap(page)).toBeLessThan(2);
  await expect(page.locator("#latest")).toHaveCount(0);
});

test("a reply with pictures keeps the chat at its end while its text arrives", async ({ page }) => {
  await slowPictures(page, 40);
  await openChat(page, earlier(4));
  await captureChannel(page, "send_prompt");
  await page.locator("#ask").fill("How does it work?");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "sendChatEvent"))).toBe("function");

  for (let lines = 0; lines < 12; lines++) {
    await page.evaluate(html => Reflect.get(window, "sendChatEvent")({ kind: "text", segment: 0, html }), pictured(lines));
    await page.waitForTimeout(lines % 3 ? 30 : 200);
  }
  await picturesDrawn(page);
  await expect.poll(() => gap(page)).toBeLessThan(2);
  await expect(page.locator("#latest")).toHaveCount(0);
});

test("Latest goes to the end of a reply whose pictures are redrawn", async ({ page }) => {
  await slowPictures(page, 40);
  await openChat(page, earlier(4));
  await captureChannel(page, "send_prompt");
  await page.locator("#ask").fill("How does it work?");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "sendChatEvent"))).toBe("function");
  const arrive = (lines: number) => page.evaluate(html => Reflect.get(window, "sendChatEvent")({ kind: "text", segment: 0, html }), pictured(lines));
  await arrive(3);
  await picturesDrawn(page);
  await page.locator("#body").evaluate(body => { body.scrollTop -= 500; });
  await expect(page.locator("#latest")).toBeVisible();
  const scrolled = await scrollTop(page);

  await arrive(4);
  await picturesDrawn(page);
  expect(await scrollTop(page)).toBe(scrolled);

  await page.locator("#latest").click();
  await arrive(5);
  await picturesDrawn(page);
  await expect.poll(() => gap(page)).toBeLessThan(2);
  await expect(page.locator("#latest")).toHaveCount(0);
});

// Each new text makes the reply's pictures again. One the browser still has
// gets its size back before the next frame, after the log went to the shorter
// end, and that scroll read as the reader's.
test("a picture made again in one frame does not take the chat off its end", async ({ page }) => {
  await openChat(page, earlier(4));
  await captureChannel(page, "send_prompt");
  await page.locator("#ask").fill("How does it work?");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "sendChatEvent"))).toBe("function");
  await page.evaluate(() => {
    const native = Object.getOwnPropertyDescriptor(Element.prototype, "innerHTML");
    const write = native?.set;
    if (!native || !write) throw new Error("no innerHTML to wrap");
    Object.defineProperty(Element.prototype, "innerHTML", { ...native, set(this: Element, html: string) {
      write.call(this, html);
      const picture = this.querySelector<HTMLElement>(".picture");
      const sized = new MessageChannel();
      sized.port1.onmessage = () => { if (picture) picture.style.height = "500px"; };
      sized.port2.postMessage(null);
    } });
  });
  const arrive = (lines: number) => page.evaluate(html => Reflect.get(window, "sendChatEvent")({ kind: "text", segment: 0, html }), `<div class="picture"></div>${"<p>It sprays ink onto a belt.</p>".repeat(lines)}`);

  for (let lines = 1; lines < 9; lines++) {
    await arrive(lines);
    await settle(page);
    await expect.poll(() => gap(page)).toBeLessThan(2);
  }
  await expect(page.locator("#latest")).toHaveCount(0);

  // Latest takes the log back to its end, and it stays there as more arrives.
  await page.locator("#body").evaluate(body => { body.scrollTop -= 300; });
  await page.locator("#latest").click();
  await arrive(9);
  await settle(page);
  await expect.poll(() => gap(page)).toBeLessThan(2);
  await expect(page.locator("#latest")).toHaveCount(0);
});

for (const at of ["end", "middle"] as const) {
  test(`the keyboard taking part of the window keeps a chat read at its ${at} there`, async ({ page }) => {
    await page.setViewportSize({ width: 412, height: 860 });
    await openChat(page, earlier(6));
    await expect.poll(() => gap(page)).toBeLessThanOrEqual(1);
    if (at === "middle") await page.locator("#body").evaluate(body => { body.scrollTop -= 600; });
    await settle(page);
    const before = await scrollTop(page);

    await page.setViewportSize({ width: 412, height: 500 });
    await settle(page);

    if (at === "end") expect(await gap(page)).toBeLessThanOrEqual(1);
    else expect(await scrollTop(page)).toBe(before);
  });
}
