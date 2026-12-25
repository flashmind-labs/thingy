import { expect, test, type Locator, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const asked = (text: string, at: number) => ({ role: "user", text, at, images: [], model: "", thinking: "" });
const said = (...steps: unknown[]) => ({ role: "assistant", steps, replies: [], model: "" });
const text = (html: string) => ({ kind: "text", html });
const step = (label: string) => ({ kind: "tool", name: "run_command", label, success: true, route: null, file: null, images: [], products: null, cards: null, chart: null });
const filler = (from: number, count: number) => Array.from({ length: count }, (_, i) => [asked(`Question ${from + i}`, from + i), said(text(`<p>${"A long answer. ".repeat(120)}</p>`))]).flat();

async function openChat(page: Page, turns: unknown[], detail: "full" | "simple" = "full") {
  await openDesktop(page, { status: linked, open_session: turns, session_agents: [], session_files: [], session_sources: [], list_apps: [] }, detail);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#body .turn").first()).toBeVisible();
}

async function openFind(page: Page) {
  const mac = await page.evaluate(() => /Mac/.test(navigator.userAgent));
  await page.keyboard.press(mac ? "Meta+f" : "Control+f");
  const search = page.getByRole("search", { name: "Search conversation" });
  return { search, input: search.getByRole("textbox"), status: search.locator("output") };
}

interface Painted { matches: number; current: number; box: { x: number; y: number; right: number; bottom: number } }

/// What the chat really shows of the two match colours, read from a picture of it.
async function painted(page: Page): Promise<Painted> {
  const area = await page.locator("#body").boundingBox();
  if (!area) throw new Error("no chat");
  const picture = (await page.screenshot({ clip: area, scale: "css", animations: "disabled" })).toString("base64");

  return page.evaluate(async ({ picture, area }) => {
    const bitmap = await createImageBitmap(new Blob([Uint8Array.from(atob(picture), c => c.charCodeAt(0))], { type: "image/png" }));
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height), context = canvas.getContext("2d");
    if (!context) throw new Error("no canvas");
    context.drawImage(bitmap, 0, 0);
    const { data } = context.getImageData(0, 0, bitmap.width, bitmap.height);
    const near = (at: number, colour: number[]) => colour.every((value, i) => Math.abs((data[at + i] ?? 0) - value) < 6);
    const found = { matches: 0, current: 0, box: { x: Infinity, y: Infinity, right: 0, bottom: 0 } };

    for (let at = 0; at < data.length; at += 4) {
      if (near(at, [0x66, 0x52, 0x18])) found.matches++;
      if (!near(at, [0xf0, 0xc1, 0x4b])) continue;
      const x = area.x + (at / 4) % bitmap.width, y = area.y + Math.floor(at / 4 / bitmap.width);
      found.current++;
      found.box = { x: Math.min(found.box.x, x), y: Math.min(found.box.y, y), right: Math.max(found.box.right, x), bottom: Math.max(found.box.bottom, y) };
    }

    return found;
  }, { picture, area });
}

/// Waits until the current match is painted, whole, inside `target` and not under the find bar.
async function expectCurrentIn(page: Page, target: Locator, width = 25) {
  await expect.poll(async () => {
    const { current, box } = await painted(page), at = await target.boundingBox();
    const bar = await page.locator(".chat-find").boundingBox();
    if (current < 60 || !at || !bar) return `painted ${current}`;
    const within = box.x >= at.x - 2 && box.right <= at.x + at.width + 2 && box.y >= at.y - 4 && box.bottom <= at.y + at.height + 4;
    const covered = box.right > bar.x && box.x < bar.x + bar.width && box.y < bar.y + bar.height + 4;
    return within && !covered && box.right - box.x >= width ? "shown" : JSON.stringify({ box, at, covered });
  }).toBe("shown");
}

test("each match is painted, and each step scrolls the chat to the current one", async ({ page }) => {
  test.slow();
  const errors = pageErrors(page);
  await openChat(page, [
    asked("Where is the walrus?", 1), said(text('<p>See <a href="https://example.com">the Walrus page</a> first.</p>')),
    ...filler(2, 5), asked("And then?", 8), said(text("<p>Run <code>walrus</code> once.</p>")),
    ...filler(9, 5), asked("Last one", 15), said(text("<p>A <em>wal</em>rus again.</p>")),
  ]);
  const { search, input, status } = await openFind(page);
  await input.fill("walrus");
  const places = [
    page.locator("#body .said", { hasText: "Where is the walrus?" }), page.locator("#body a", { hasText: "Walrus page" }),
    page.locator("#body code", { hasText: "walrus" }), page.locator("#body p", { hasText: "walrus again" }),
  ] as const;

  await expect(status).toHaveText("1 of 4");
  await expectCurrentIn(page, places[0]);
  expect((await painted(page)).matches).toBeGreaterThan(60);
  await input.press("Enter");
  await expect(status).toHaveText("2 of 4");
  await expectCurrentIn(page, places[1]);
  await search.getByRole("button", { name: "Next match (Enter)" }).click();
  await expect(status).toHaveText("3 of 4");
  await expectCurrentIn(page, places[2]);
  await input.press("Enter");
  await expectCurrentIn(page, places[3]);
  await input.press("Shift+Enter");
  await expect(status).toHaveText("3 of 4");
  await expectCurrentIn(page, places[2]);
  await search.getByRole("button", { name: "Previous match (Shift+Enter)" }).click();
  await expect(status).toHaveText("2 of 4");
  await expectCurrentIn(page, places[1]);

  await search.getByRole("button", { name: "Use regular expression" }).click();
  await input.fill("wal.us aga");
  await expect(status).toHaveText("1 of 1");
  await expectCurrentIn(page, places[3]);

  await input.press("Escape");
  await expect(search).toHaveCount(0);
  await expect.poll(async () => { const { matches, current } = await painted(page); return matches + current; }).toBe(0);
  expect(errors).toEqual([]);
});

test("only text the chat can show is counted, and text cut short comes into view", async ({ page }) => {
  await openChat(page, [
    asked("Look around", 1), said(step(`Running ${"near and far ".repeat(20)}walrus`), text("<p>Nothing there.</p>")),
    ...filler(2, 5),
  ], "simple");
  const { input, status } = await openFind(page);
  await input.fill("you");
  await expect(status).toHaveText("No matches");

  await page.locator("#body .hd[data-turn]").first().evaluate(fold => { if (fold instanceof HTMLElement && fold.getAttribute("aria-expanded") === "false") fold.click(); });
  const target = page.locator("#body .tt", { hasText: "walrus" });
  await input.fill("walrus");
  await expect(status).toHaveText("1 of 1");
  await expectCurrentIn(page, target);
  await input.press("Escape");
  expect(await target.evaluate(line => line.scrollLeft)).toBe(0);
});

test("the sources under a reply are found", async ({ page }) => {
  await openDesktop(page, { status: linked, open_session: [asked("Look it up", 1), said(text("<p>Here.</p>"))], session_agents: [], session_files: [], list_apps: [],
    session_sources: [{ message: 1, sources: [{ title: "One", url: "https://walrus.example/one" }, { title: "Two", url: "https://walrus.example/two" }] }] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#body .dsrc")).toHaveCount(2);
  const { input, status } = await openFind(page);
  await input.fill("walrus.example");
  await expect(status).toHaveText("1 of 2");
  await expectCurrentIn(page, page.locator("#body .dsrc").first());
  await input.fill("examplew");
  await expect(status).toHaveText("No matches");
});

test("a reply that streams in keeps its text and the current match while find is open", async ({ page }) => {
  test.slow();
  const errors = pageErrors(page);
  await openChat(page, [asked("Where is the walrus?", 1), said(text("<p>The walrus is here.</p>")), ...filler(2, 5)]);
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(called: string, args?: Record<string, unknown>) => {
      if (called === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "sendChatEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(called, args);
    };
  });
  await page.locator("#ask").fill("Another walrus");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "sendChatEvent"))).toBe("function");
  const arrive = (html: string) => page.evaluate(html => Reflect.get(window, "sendChatEvent")({ kind: "text", segment: 0, html }), html);
  await page.evaluate(() => Reflect.get(window, "sendChatEvent")({ kind: "started", run_id: "run-1" }));
  await arrive("<p>One walrus</p>");

  const { input, status } = await openFind(page);
  await input.fill("walrus");
  await expect(status).toHaveText("1 of 4");
  await input.press("Enter");
  const target = page.locator("#body p", { hasText: "The walrus is here." });
  await expectCurrentIn(page, target);

  await arrive("<p>One walrus and a second walrus</p>");
  await expect(status).toHaveText("2 of 5");
  await arrive(`<p>One walrus and a second walrus</p><p>${"More text. ".repeat(200)}</p><p>The third walrus.</p>`);
  await expect(status).toHaveText("2 of 6");
  await expectCurrentIn(page, target);
  await expect(page.locator("#body .dreplytext").last().locator("p").first()).toHaveText("One walrus and a second walrus");

  await input.press("Shift+Enter");
  await input.press("Shift+Enter");
  await expect(status).toHaveText("6 of 6");
  await expectCurrentIn(page, page.locator("#body p", { hasText: "The third walrus." }));
  expect(errors).toEqual([]);
});

test("search keeps its field and draft while results and regex mode change", async ({ page }, info) => {
  const user = { role: "user", text: "Find the answer", at: 1, images: [], model: "", thinking: "" };
  const answer = { role: "assistant", steps: [{ kind: "text", html: "<p>First answer and second answer.</p>" }], replies: [], model: "" };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [user, answer], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#body")).toContainText("second answer");
  await page.keyboard.press(info.project.name === "Windows" ? "Control+f" : "Meta+f");
  const search = page.getByRole("search", { name: "Search conversation" }), input = search.getByRole("textbox");
  await input.fill("answer");
  await expect(search.locator("output")).toContainText("of 3");
  await input.evaluate(el => Reflect.set(window, "findInput", el));
  await search.getByRole("button", { name: "Use regular expression" }).click();
  await expect(input).toBeFocused();
  expect(await input.evaluate(el => el === Reflect.get(window, "findInput"))).toBe(true);
  await input.fill("[");
  await expect(search.locator("output")).toHaveText("Invalid regex");
  await expect(input).toHaveAttribute("aria-invalid", "true");
  await search.getByRole("button", { name: "Close search (Esc)" }).click();
  await expect(search).toHaveCount(0);
});

test("opening and closing find keeps the reader's place", async ({ page }) => {
  await openChat(page, filler(1, 6));
  const body = page.locator("#body"), line = page.locator("#body .said", { hasText: "Question 5" });
  await body.evaluate(el => { el.scrollTop -= 700; });
  await expect(page.locator("#latest")).toBeVisible();
  const top = async () => Math.round((await line.boundingBox())?.y ?? Number.NaN);
  const before = await top();
  const { search, input } = await openFind(page);
  await expect(input).toBeFocused();
  expect(await top()).toBe(before);
  await input.press("Escape");
  await expect(search).toHaveCount(0);
  expect(await top()).toBe(before);
});
