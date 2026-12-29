import { expect, test, type Page } from "@playwright/test";
import { captureRun, openDesktop, pageErrors, runEvents } from "./harness.ts";

const PLACES = ["Elevation", "Breathing", "The monastery", "The airport", "Economy"];
const section = (name: string, index: number) => `<h2>${index + 1}. ${name}</h2><p>${`About ${name.toLowerCase()}. `.repeat(60)}</p><table><thead><tr><th>Fact</th><th>Value</th></tr></thead><tbody>${"<tr><td>Height</td><td>2,350 m</td></tr>".repeat(8)}</tbody></table><ul><li>First point</li><li>Marker ${name}</li></ul>`;
const reply = (count = PLACES.length) => `<p>The answer in short.</p>${PLACES.slice(0, count).map(section).join("")}`;
const asked = (text: string, at: number) => ({ role: "user", text, at, images: [], model: "", thinking: "" });
const said = (html: string) => ({ role: "assistant", steps: [{ kind: "text", html }], replies: [], model: "" });

async function openChat(page: Page, turns: unknown[], responses: Record<string, unknown> = {}) {
  await openDesktop(page, { open_session: turns, session_agents: [], session_files: [], session_sources: [], list_apps: [], ...responses }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#body .turn").first()).toBeVisible();
}

const list = (page: Page) => page.getByRole("navigation", { name: "Sections of this reply" });
const pager = (page: Page) => page.getByRole("group", { name: "Pages of this reply" });
const heading = (page: Page, name: string) => page.locator("#body h2", { hasText: name });
/// How far below the top of the chat `name`'s heading is.
const fromTop = (page: Page, name: string) => heading(page, name).evaluate(el => el.getBoundingClientRect().top - el.closest("#body")!.getBoundingClientRect().top);
/// Waits until `name`'s heading is within `room` below the top of the chat.
const atTop = (page: Page, name: string, room: number) => expect.poll(async () => { const top = await fromTop(page, name); return top >= 0 && top < room ? "there" : top; }).toBe("there");

test("a long reply lists its sections beside it, marks the one being read and goes to another", async ({ page }) => {
  await page.setViewportSize({ width: 1480, height: 900 });
  await openChat(page, [asked("Short one", 1), said("<h2>One</h2><p>Text</p>"), asked("Tell me in detail", 2), said(reply())]);
  await expect(list(page)).toHaveCount(1);
  const current = list(page).locator("[aria-current]");
  await expect(current).toHaveText("5. Economy");

  await list(page).getByRole("button", { name: "2. Breathing" }).click();
  await expect(current).toHaveText("2. Breathing");
  await atTop(page, "Breathing", 40);

  const text = (await page.locator("#body .dreplytext").last().boundingBox())!, beside = (await list(page).boundingBox())!, prompt = (await page.locator("#bar .dinput.dgrow").boundingBox())!;
  expect(beside.x).toBeGreaterThan(text.x + text.width);
  const sent = (await page.locator("#body .dcoderen.user").last().boundingBox())!;
  expect(text.width).toBeCloseTo(680, 0);
  expect(beside.x + beside.width).toBeLessThanOrEqual(prompt.x + prompt.width);
  // The two sides of the chat stand apart: what the user sent ends at the message box's edge, past the reply.
  expect(sent.x + sent.width).toBeCloseTo(prompt.x + prompt.width, 0);
  expect(sent.x + sent.width).toBeGreaterThan(text.x + text.width + 200);
  expect(await page.locator("#body").evaluate(el => el.scrollWidth - el.clientWidth)).toBe(0);
});

test("the chat makes room for the sections in a narrower window", async ({ page }) => {
  await page.setViewportSize({ width: 1210, height: 900 });
  await openChat(page, [asked("Tell me in detail", 1), said(reply())]);
  const room = (await page.locator("#main").boundingBox())!, text = (await page.locator("#body .dreplytext").boundingBox())!, beside = (await list(page).boundingBox())!;
  expect(room.width).toBeLessThan(1008);
  await expect(list(page).locator(".dsections-list")).toBeVisible();
  expect(beside.x).toBeGreaterThan(text.x + text.width);
  expect(beside.x + beside.width).toBeLessThanOrEqual(room.x + room.width);
  expect(text.width).toBeGreaterThanOrEqual(640);
  expect(text.width).toBeLessThan(680);
  expect(await page.locator("#body").evaluate(el => el.scrollWidth - el.clientWidth)).toBe(0);
});

test("only a table that needs the room reaches past the text, and never to the window's edge", async ({ page }) => {
  const table = (cells: string[]) => `<table><thead><tr>${cells.map((_, i) => `<th>Column ${i + 1}</th>`).join("")}</tr></thead><tbody><tr>${cells.map(cell => `<td>${cell}</td>`).join("")}</tr></tbody></table>`;
  await page.setViewportSize({ width: 1300, height: 800 });
  await openChat(page, [asked("Compare them", 1), said(`<p>Here.</p>${table(["Short", "Also short"])}${table(Array.from({ length: 4 }, () => "A long cell that says a good deal about it"))}`)]);

  const text = (await page.locator("#body .dreplytext").boundingBox())!, room = (await page.locator("#body").boundingBox())!;
  const small = (await page.locator("#body table").first().boundingBox())!, wide = (await page.locator("#body table").last().boundingBox())!;
  expect(small.x + small.width).toBeLessThanOrEqual(text.x + text.width + 1);
  expect(wide.x).toBeCloseTo(text.x, 0);
  expect(wide.x + wide.width).toBeGreaterThan(text.x + text.width + 40);
  expect(wide.x + wide.width).toBeLessThan(room.x + room.width - 24);
  expect(await page.locator("#body").evaluate(el => el.scrollWidth - el.clientWidth)).toBe(0);
});

test("pages show one section at a time, by button and arrow, and the choice is kept", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page, [asked("Tell me in detail", 1), said(reply())]);
  await page.locator("#body").evaluate(el => { el.scrollTop = 0; });
  await expect(list(page).locator("[aria-current]")).toHaveText("1. Elevation");
  await page.getByRole("button", { name: "Pages" }).click();
  await expect(page.locator("#body h2:visible")).toHaveText(["1. Elevation"]);
  await expect(pager(page)).toContainText("1 of 5");
  await expect(pager(page).getByRole("button", { name: "Previous" })).toBeDisabled();

  await pager(page).getByRole("button", { name: "Next: 2. Breathing" }).click();
  await expect(page.locator("#body h2:visible")).toHaveText(["2. Breathing"]);
  // The page starts at its top, although the button clicked was at its end.
  await atTop(page, "Breathing", 80);
  await expect(pager(page)).toBeInViewport();

  await page.locator("#ask").focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.locator("#body h2:visible")).toHaveText(["3. The monastery"]);
  await page.locator("#ask").fill("why");
  await page.keyboard.press("ArrowLeft");
  await expect(page.locator("#body h2:visible")).toHaveText(["3. The monastery"]);
  await page.locator("#ask").fill("");

  await page.getByRole("button", { name: "Scroll", exact: true }).click();
  await expect(page.locator("#body h2:visible")).toHaveCount(5);
  await atTop(page, "The monastery", 80);

  const saved = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_appearance").map(call => Reflect.get(Object(call.args.change), "reading")));
  expect(saved).toEqual(["pages", "scroll"]);
  expect(errors).toEqual([]);
});

test("a page stays as it is while the next ones are written", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page, [asked("Hello", 1), said("<p>Hello.</p>")], { appearance: { detail: "simple", reading: "pages" } });
  await captureRun(page);
  await page.locator("#ask").fill("Tell me in detail");
  await page.locator("#ask").press("Enter");
  const send = await runEvents(page);
  await send({ kind: "started", run_id: "run-1" });
  await send({ kind: "text", segment: 0, html: reply(4) });
  await expect(pager(page)).toContainText("1 of 4 so far");
  await expect(page.locator("#body h2:visible")).toHaveText(["1. Elevation"]);
  const first = page.locator("#body .dreplytext").last().locator("p").first();
  await first.evaluate(el => Reflect.set(window, "firstBlock", el));
  await page.locator("#body").hover();
  await page.mouse.wheel(0, -200);
  // The chat let go of its end.
  await expect(page.locator("#latest")).toBeVisible();
  // WebKit glides after the wheel.
  let before = Number.NaN;
  await expect.poll(async () => { const last = before; before = await fromTop(page, "Elevation"); return before === last; }).toBe(true);

  await send({ kind: "text", segment: 0, html: reply(5) });
  await expect(pager(page)).toContainText("1 of 5 so far");
  await expect(page.locator("#body h2:visible")).toHaveText(["1. Elevation"]);
  expect(Math.abs(await fromTop(page, "Elevation") - before)).toBeLessThan(2);
  expect(await first.evaluate(el => el === Reflect.get(window, "firstBlock"))).toBe(true);
  expect(errors).toEqual([]);
});

test("find counts every page and turns to the one with the match", async ({ page }) => {
  await openChat(page, [asked("Tell me in detail", 1), said(reply())], { appearance: { detail: "simple", reading: "pages" } });
  await expect(page.locator("#body h2:visible")).toHaveText(["1. Elevation"]);
  await page.keyboard.press(await page.evaluate(() => /Mac/.test(navigator.userAgent)) ? "Meta+f" : "Control+f");
  const search = page.getByRole("search", { name: "Search conversation" }), input = search.getByRole("textbox");
  await input.fill("marker");
  await expect(search.locator("output")).toHaveText("1 of 5");
  await input.press("Enter");
  await input.press("Enter");
  await expect(search.locator("output")).toHaveText("3 of 5");
  await expect(page.locator("#body h2:visible")).toHaveText(["3. The monastery"]);
  await expect(page.locator("#body li", { hasText: "Marker The monastery" })).toBeInViewport();
});

test("a narrow chat has one line that opens the sections", async ({ page }) => {
  await page.setViewportSize({ width: 980, height: 800 });
  await openChat(page, [asked("Tell me in detail", 1), said(reply())]);
  const line = list(page).locator(".dsections-now");
  await expect(line).toContainText("5 of 5");
  await expect(list(page).locator(".dsections-list")).toBeHidden();
  await line.click();
  await list(page).getByRole("button", { name: "3. The monastery", exact: true }).click();
  await expect(line).toContainText("3 of 5");
  await expect(list(page).locator(".dsections-list")).toBeHidden();
  // The heading is below the line, not under it.
  const bar = (await list(page).boundingBox())!;
  await expect.poll(async () => (await heading(page, "The monastery").boundingBox())!.y).toBeGreaterThanOrEqual(bar.y + bar.height - 1);
  await expect(heading(page, "The monastery")).toBeInViewport();
});
