import { expect, test, type Locator, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };

const block = [
  "root = Stack([head, metrics, chart, table, form, acts])",
  'head = Heading("Trip to Lisbon", "3 nights in May")',
  "metrics = Grid([m1, m2])",
  'm1 = Stat("Flights", "418 EUR", "2 left at this price", "warn")',
  'm2 = Stat("Hotel", "3 nights", "free cancellation", "ok")',
  'chart = BarChart("Price by day", [Bar("Friday", 310, 262, "ok")])',
  'table = Table(["Day", "Plan"], [["Friday", "Alfama walk"]])',
  'form = Form("booking", [Select("seat", "Seat", ["aisle", "window"]), Input("name", "Name", "Ada"), Toggle("bag", "Checked bag", "23 kg", true)], "Book it")',
  'acts = Actions([Button("Show cheaper days", @ToAssistant("Show me cheaper days"), "secondary")])',
].join("\n");

const code = (source: string, streaming = false) => `<pre><code class="language-openui${streaming ? "-streaming" : ""}">${source}</code></pre>`;

/// Sends the message that a card shows first.
async function confirm(card: Locator, message: string) {
  await expect(card.getByRole("group", { name: "This card wants to send a message as you" })).toContainText(message);
  await expect(card.locator("xpath=(ancestor-or-self::*|descendant::*)[@data-settling]")).toHaveCount(0);
  await card.getByRole("button", { name: "Send this message" }).click();
}

test("openui blocks in a chat reply draw natively, follow the skin, and send button and form answers as prompts", async ({ page }) => {
  const history = [
    { role: "user", text: "Plan my trip", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html: `<p>Here is the plan:</p>${code(block)}` }], replies: [], model: "" },
  ];
  await openDesktop(page, { status: linked, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const ready = page.locator('.oui-block[data-openui="ready"]');
  await expect(ready).toBeVisible();
  await expect(ready).toContainText("Trip to Lisbon");
  await expect(ready).toContainText("418 EUR");
  await expect(ready).toContainText("Alfama walk");
  // The source the block was drawn from stays out of sight.
  await expect(page.locator("pre:has(> code.language-openui)")).toBeHidden();

  // The block takes its colours from the skin.
  const stat = ready.locator(".oui-stat").first();
  const before = await stat.evaluate(el => getComputedStyle(el).backgroundColor);
  await page.evaluate(() => document.documentElement.setAttribute("data-skin", "nord"));
  expect(await stat.evaluate(el => getComputedStyle(el).backgroundColor)).not.toEqual(before);
  await page.evaluate(() => document.documentElement.setAttribute("data-skin", "classic"));

  // A table fills its card instead of taking the reply's Markdown table look.
  const [wrap, table] = await ready.evaluate(el => [
    el.querySelector(".oui-table-wrap")?.getBoundingClientRect().width ?? 0,
    el.querySelector(".oui-table")?.getBoundingClientRect().width ?? 0,
  ]);
  expect(table).toBeGreaterThan(wrap * 0.9);

  // A draft in the prompt field survives a button's send.
  await page.locator("#ask").fill("half a thought");
  await ready.getByRole("button", { name: "Show cheaper days" }).click();
  await confirm(ready, "Show me cheaper days");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.message))).toEqual(["Show me cheaper days"]);
  await expect(page.locator(".dcoderen.user").last()).toContainText("Show me cheaper days");
  await expect(page.locator("#ask")).toHaveValue("half a thought");

  // The form sends what the reader chose, as one prompt.
  await ready.getByLabel("Seat").selectOption("window");
  // Keys typed in a field stay in it, and Return sends the form, not the prompt field.
  await ready.getByLabel("Name").fill("");
  await ready.getByLabel("Name").pressSequentially("Grace");
  await ready.getByRole("switch", { name: "Checked bag" }).click();
  await ready.getByLabel("Name").press("Enter");
  await confirm(ready, "- name: Grace");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.message)))
    .toContain("Form booking:\n- seat: window\n- name: Grace\n- bag: no");

  await ready.getByRole("button", { name: "Source" }).click();
  await expect(ready.locator(".oui-source")).toContainText("root = Stack");
  await ready.getByRole("button", { name: "View UI" }).click();
  await expect(ready).toContainText("Trip to Lisbon");
});

test("a streaming openui block draws line by line, keeps a form's edits, and unlocks when its fence closes", async ({ page }) => {
  await openDesktop(page, { status: linked, open_session: [], session_agents: [], session_files: [], session_sources: [] });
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
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  await page.locator("#ask").fill("Plan");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "sendChatEvent"))).toBe("function");
  const stream = (html: string) => page.evaluate(value => Reflect.get(window, "sendChatEvent")({ kind: "text", segment: 0, html: value }), html);

  // A half-written line draws what is whole and leaves the text around it alone.
  await stream(`<p>Sure.</p>${code('root = Stack([head, form])\nhead = Heading("Pick a se', true)}`);
  const streaming = page.locator('.oui-block[data-openui="streaming"]');
  await expect(streaming).toContainText("Pick a se");
  await expect(page.locator(".dcoderen.agent")).toContainText("Sure.");
  await streaming.evaluate(el => el.setAttribute("data-identity", "kept"));

  const lines = 'root = Stack([head, form])\nhead = Heading("Pick a seat")\nform = Form("seat", [Input("row", "Row", "12")], "Choose")';
  await stream(`<p>Sure.</p>${code(lines, true)}`);
  await expect(streaming.getByRole("button", { name: "Choose" })).toBeDisabled();

  // The fence closes and more text follows: the same block, now live.
  await stream(`<p>Sure.</p>${code(lines)}<p>Tell me</p>`);
  const ready = page.locator('.oui-block[data-openui="ready"]');
  await expect(ready).toHaveAttribute("data-identity", "kept");
  await expect(ready.getByRole("button", { name: "Choose" })).toBeEnabled();
  await ready.getByLabel("Row").fill("14");
  await stream(`<p>Sure.</p>${code(lines)}<p>Tell me which row.</p>`);
  await expect(page.locator(".dcoderen.agent")).toContainText("Tell me which row.");
  await expect(ready.getByLabel("Row")).toHaveValue("14");
  await expect(page.locator(".oui-block")).toHaveCount(1);

  // The reply still runs, so the answer waits in the queue like a typed prompt.
  await ready.getByRole("button", { name: "Choose" }).click();
  await confirm(ready, "Form seat:");
  await expect(page.locator("#queue")).toContainText("Form seat:");
});

async function openReply(page: Page, source: string, answers: Record<string, unknown> = {}) {
  const history = [
    { role: "user", text: "Show me", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html: `<p>Here:</p>${code(source)}` }], replies: [], model: "" },
  ];
  await openDesktop(page, { status: linked, open_session: history, session_agents: [], session_files: [], session_sources: [], ...answers });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
}

const TINY_PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIHWP4z8DwHwAFgAI/ScLttAAAAABJRU5ErkJggg==", "base64");

test("openui product rows show thumbnails, prices and badges, open links on click, hide broken images, and ignore unsafe urls", async ({ page }) => {
  await page.route("https://cdn.example.test/good.png", route => route.fulfill({ status: 200, contentType: "image/png", body: TINY_PNG }));
  await page.route("https://cdn.example.test/broken.png", route => route.fulfill({ status: 404, body: "" }));

  await openReply(page, [
    "root = Stack([items])",
    "items = List([p1, p2, p3])",
    'p1 = ProductRow("Sunrise Escape Tee", "https://www.example.test/p/sunrise", "100% cotton", "45 EUR", "https://cdn.example.test/good.png", "Cotton", "ok")',
    'p2 = ProductRow("Merino Beanie", "https://www.shop.example.test/beanie", "", "64 EUR", "https://cdn.example.test/broken.png", "Sold out", "warn")',
    'p3 = ProductRow("Unsafe Item", "javascript:alert(1)", "Ignored link")',
  ].join("\n"));

  const ready = page.locator('.oui-block[data-openui="ready"]');
  const opened = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_url").map(call => call.args.url));

  const first = ready.getByRole("button", { name: /Sunrise Escape Tee/ });
  await expect(first).toContainText("100% cotton");
  await expect(first).toContainText("45 EUR");
  await expect(first).toContainText("Cotton");
  const thumb = first.locator(".oui-prod-img img");
  await expect(thumb).toHaveClass(/on/);

  // Clicking the thumbnail opens the product page rather than the reply image viewer.
  await thumb.click();
  await expect.poll(opened).toEqual(["https://www.example.test/p/sunrise"]);
  await expect(page.locator("#viewer")).toBeHidden();

  // Omitted subtitle falls back to the store host, and a broken thumbnail collapses away.
  const second = ready.getByRole("button", { name: /Merino Beanie/ });
  await expect(second).toContainText("shop.example.test");
  await expect(second).toContainText("64 EUR");
  await expect(second.locator(".oui-prod-img")).toHaveCount(0);
  await second.click();
  await expect.poll(opened).toEqual(["https://www.example.test/p/sunrise", "https://www.shop.example.test/beanie"]);

  // A non-http(s) URL renders as text, never a clickable link.
  await expect(ready.getByRole("button", { name: /Unsafe Item/ })).toHaveCount(0);
  await expect(ready).toContainText("Unsafe Item");
});

const layouts = [
  "root = Stack([split, more])",
  'split = Split([price, week], [plan], "2:1")',
  'price = LineChart("ACME price", [Line("ACME", [{time: 1767225600000, value: 10}, {time: 1767312000000, value: 14}, {time: 1767398400000, value: 12}])], "EUR")',
  'week = LineChart("Rain", [Line("Porto", [3, 8, 5]), Line("Lisbon", [1, 2, 6])], "mm", ["Mon", "Tue", "Wed"])',
  'plan = Timeline([Event("Fri 09:10", "Fly to Lisbon", "Gate B4", "ok"), Event("Sun 18:00", "Fly home")])',
  'more = Section("Passenger", [form], false)',
  'form = Form("seat", [Input("row", "Row", "", "", true)], "Choose")',
].join("\n");

test("openui split puts its sidebar beside the content, and under it when narrow", async ({ page }) => {
  await openReply(page, layouts);
  const ready = page.locator('.oui-block[data-openui="ready"]');
  const [main, side] = [ready.locator(".oui-split-areas > div").first(), ready.locator(".oui-split-areas > div").last()];
  const boxes = async () => {
    const [a, b] = [await main.boundingBox(), await side.boundingBox()];
    if (!a || !b) throw new Error("The split is not drawn");
    return { a, b };
  };

  const wide = await boxes();
  expect(wide.b.x).toBeGreaterThan(wide.a.x + wide.a.width);
  expect(wide.a.width / wide.b.width).toBeCloseTo(2, 1);

  // The reply's own width decides, not the window's.
  await ready.evaluate(el => { el.style.width = "360px"; });
  await expect.poll(async () => { const { a, b } = await boxes(); return b.y >= a.y + a.height && b.x === a.x; }).toBe(true);
  // A chart measures its new width on the next frame.
  await expect.poll(() => ready.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
});

test("openui line charts plot times and labels, name their lines, and wait for data", async ({ page }) => {
  await openReply(page, [...layouts.split("\n").slice(1), "root = Stack([split, more, empty])", 'empty = LineChart("Later", [Line("None", [])])'].join("\n"));
  const ready = page.locator('.oui-block[data-openui="ready"]');

  const price = ready.getByRole("img", { name: "ACME price" });
  await expect(price.locator('path[fill="none"]')).toHaveCount(1);
  await price.hover();
  await expect(price.locator(".tipc")).toContainText("14");

  const week = ready.getByRole("img", { name: "Rain" });
  await expect(week.locator('path[fill="none"]')).toHaveCount(2);
  await expect(week).toContainText("Tue");
  await expect(ready.locator(".oui-lines-legend")).toContainText("Lisbon");
  await expect(ready).toContainText("No data yet");
  expect(await ready.innerHTML()).not.toContain("NaN");
});

test("openui stock charts read their prices and switch range, and bars stand side by side", async ({ page }) => {
  await openReply(page, [
    "root = Stack([one, two, bars])",
    'one = StockChart(["acme"], "1mo")',
    'two = StockChart(["ACME", "OTHER"], "5d")',
    'bars = LineChart("Sales", [Line("Porto", [3, 8]), Line("Lisbon", [1, 2])], "", ["Mon", "Tue"], "bar")',
  ].join("\n"), {
    stock_chart: {
      title: "Acme Inc (ACME)", kind: "area", x: "time", categories: [], unit: "USD", source: "Yahoo Finance",
      series: [{ name: "ACME", points: [{ x: 1767225600000, y: 100 }, { x: 1767312000000, y: 110 }] }],
      stock: { symbol: "ACME", name: "Acme Inc", exchange: "Test", currency: "USD", range: "5d", last: 110, previous: 100 },
    },
  });
  const charts = page.locator('.oui-block[data-openui="ready"] .oui-chart');
  const calls = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "stock_chart").map(call => `${call.args.symbol} ${call.args.range}`));

  const one = charts.nth(0);
  await expect(one).toContainText("+10.00%");
  await one.getByRole("button", { name: "1Y" }).click();
  await expect.poll(calls).toEqual(["ACME 1mo", "ACME 5d", "OTHER 5d", "ACME 1y"]);

  const two = charts.nth(1);
  await expect(two).toContainText("ACME vs ACME (5d)");
  await expect(two.locator('path[fill="none"]')).toHaveCount(2);
  await expect(two.locator(".plot")).toContainText("%");

  await expect(charts.nth(2).locator("rect")).toHaveCount(4);
});

test("an openui stock chart says when it has no prices", async ({ page }) => {
  await openReply(page, 'root = Stack([StockChart(["MISSING"])])');
  await expect(page.locator('.oui-block[data-openui="ready"]')).toContainText("No prices for MISSING");
});

test("openui cards show what they were given, open their pages, and look for a missing picture", async ({ page }) => {
  await page.route("https://cdn.example.test/good.png", route => route.fulfill({ status: 200, contentType: "image/png", body: TINY_PNG }));
  await page.route("https://cdn.example.test/broken.png", route => route.fulfill({ status: 404, body: "" }));

  await openReply(page, [
    "root = Stack([picks])",
    "picks = Cards([tee, cafe, film, gig, unsafe])",
    'tee = ProductCard("Sunrise Tee", "https://www.shop.example.test/tee", {price: 45, was: 60, currency: "EUR", image: "https://cdn.example.test/broken.png", rating: 4.6, reviews: 1204, note: "Softest"})',
    'cafe = PlaceCard("Corner Cafe", "https://cafe.example.test", {address: "Main Street 5", lat: 41.4, lng: 2.2, open: true, booking: "https://cafe.example.test/book"})',
    'film = MediaCard("A Film", "https://film.example.test", {year: 2022, creator: "Ana Example", watch: "Example TV"})',
    'gig = EventCard("A Gig", "https://gig.example.test", {start: "2026-10-18T21:00:00+02:00", venue: "The Hall", tickets: "https://gig.example.test/tickets"})',
    'unsafe = ProductCard("Bad Link", "javascript:alert(1)")',
  ].join("\n"), { find_picture: "https://cdn.example.test/good.png", distance_to: 650 });

  const cards = page.locator('.oui-block[data-openui="ready"] .oui-pick');
  await expect(cards).toHaveCount(4);
  await expect(cards.nth(0)).toContainText("shop.example.test");
  await expect(cards.nth(0)).toContainText("\u20ac45\u20ac60");
  await expect(cards.nth(0)).toContainText("4.6 \u2605 (1,204) \u00b7 Softest");
  await expect(cards.nth(0).locator("img.on")).toHaveAttribute("src", "https://cdn.example.test/good.png");
  // The picture stays in its frame, off the words and buttons under it.
  expect(await cards.nth(0).locator("img").evaluate(img => img.getBoundingClientRect().height)).toBeLessThanOrEqual(120);
  await expect(cards.nth(1)).toContainText("650 m");
  await expect(cards.nth(1)).toContainText("Open now");
  await expect(cards.nth(2)).toContainText("2022 \u00b7 Ana Example");
  await expect(cards.nth(3)).toContainText("Sun 18 Oct, 21:00");

  await cards.nth(0).getByRole("button").click();
  await cards.nth(1).getByRole("button", { name: "Corner Cafe" }).click();
  await cards.nth(3).getByRole("button", { name: "Tickets" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_url").map(call => call.args.url))).toEqual([
    "https://www.shop.example.test/tee",
    "https://maps.apple.com/?q=Corner+Cafe%2C+Main+Street+5&ll=41.4%2C2.2",
    "https://gig.example.test/tickets",
  ]);
});

test("openui timelines list events in order, and a folded section keeps its form", async ({ page }) => {
  await openReply(page, layouts);
  const ready = page.locator('.oui-block[data-openui="ready"]');
  await expect(ready.locator(".oui-timeline").getByRole("listitem")).toContainText(["Fly to Lisbon", "Fly home"]);
  const dot = (index: number) => ready.locator(".oui-event").nth(index).evaluate(el => getComputedStyle(el, "::before").backgroundColor);
  expect(await dot(0)).not.toEqual(await dot(1));

  const head = ready.getByRole("button", { name: "Passenger" });
  await expect(head).toHaveAttribute("aria-expanded", "false");
  await expect(ready.getByLabel("Row")).toBeHidden();
  await head.click();
  await ready.getByLabel("Row").fill("12");
  await head.click();
  await expect(ready.getByLabel("Row")).toBeHidden();
  await head.press("Enter");
  await expect(ready.getByLabel("Row")).toHaveValue("12");
});

test("an openui form unfolds the section that holds a field it still needs", async ({ page }) => {
  await openReply(page, ["root = Stack([form])", 'form = Form("trip", [Section("Passenger", [Input("name", "Name", "", "", true)], false)], "Book")'].join("\n"));
  const ready = page.locator('.oui-block[data-openui="ready"]');
  await expect(ready.getByLabel("Name")).toBeHidden();
  await ready.getByRole("button", { name: "Book" }).click();
  await expect(ready.getByLabel("Name")).toBeVisible();
});
