import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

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
  await expect(page.locator("#queue")).toContainText("Form seat:");
});

test("a finished openui block that draws nothing shows as code", async ({ page }) => {
  const history = [
    { role: "user", text: "Hi", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html: `<p>Oops</p>${code("this is not openui")}` }], replies: [], model: "" },
  ];
  await openDesktop(page, { status: linked, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator(".oui-host pre.dcode")).toContainText("this is not openui");
  await expect(page.locator(".oui-block")).toHaveCount(0);
});

const prompts = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.message));

async function openReply(page: Page, source: string) {
  const history = [
    { role: "user", text: "Show me", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html: `<p>Here:</p>${code(source)}` }], replies: [], model: "" },
  ];
  await openDesktop(page, { status: linked, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
}

test("an openui block keeps state: a bound field changes what other components show, and functions compute", async ({ page }) => {
  await openReply(page, [
    "root = Stack([pick, shown, extra, more, total, acts, views])",
    '$view = "week"',
    "$extra = false",
    'pick = Select("view", "Show", ["week", "month"], $view)',
    'shown = Text($view == "week" ? "Seven days" : "Thirty days")',
    'extra = Toggle("extra", "Details", "", $extra)',
    'more = $extra ? Callout("accent", "Booked by " + $view) : null',
    "spent = [120, 80, 45]",
    'total = Stat("Spent", @Sum(spent), @Count(spent) + " payments")',
    "acts = Actions([ask, month, back])",
    'ask = Button("Ask", @ToAssistant("Plan the " + $view))',
    'month = Button("Month", @Set($view, "month"))',
    'back = Button("Start over", Action([@Reset($view, $extra)]))',
    'views = Tabs([Tab("First", [Text("Tab one")]), Tab("Second", [Text("Tab two")])])',
  ].join("\n"));

  const ready = page.locator('.oui-block[data-openui="ready"]');
  await expect(ready).toContainText("Seven days");
  await expect(ready.locator(".oui-stat")).toContainText("245");
  await expect(ready.locator(".oui-stat")).toContainText("3 payments");

  // A field bound to a variable changes the text that reads it, with no round trip.
  await ready.getByLabel("Show").selectOption("month");
  await expect(ready).toContainText("Thirty days");
  await expect(ready.locator(".oui-callout")).toHaveCount(0);
  await ready.getByRole("switch", { name: "Details" }).click();
  await expect(ready.locator(".oui-callout")).toContainText("Booked by month");

  // A message is built from the state at the click.
  await ready.getByRole("button", { name: "Ask" }).click();
  await expect.poll(() => prompts(page)).toEqual(["Plan the month"]);

  // Buttons set and reset state themselves.
  await ready.getByRole("button", { name: "Start over" }).click();
  await expect(ready).toContainText("Seven days");
  await expect(ready.getByLabel("Show")).toHaveValue("week");
  await expect(ready.locator(".oui-callout")).toHaveCount(0);
  await ready.getByRole("button", { name: "Month" }).click();
  await expect(ready.getByLabel("Show")).toHaveValue("month");

  await expect(ready).toContainText("Tab one");
  await ready.getByRole("tab", { name: "Second" }).click();
  await expect(ready).toContainText("Tab two");
  await expect(ready.getByText("Tab one")).toBeHidden();
});

test("an openui button or link opens a web page in the browser, and several steps run in order", async ({ page }) => {
  await openReply(page, [
    "root = Stack([acts])",
    "acts = Actions([open, both, docs, bad])",
    'open = Button("Open trip", @OpenUrl("https://example.com/trip"))',
    'both = Button("Read", Action([@OpenUrl("https://example.com/page"), @ToAssistant("Summarize this page", {id: 7})]))',
    'docs = Link("Docs", "https://example.com/docs")',
    'bad = Button("Plain", "Just say it")',
  ].join("\n"));

  const ready = page.locator('.oui-block[data-openui="ready"]');
  const opened = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_url").map(call => call.args.url));

  await ready.getByRole("button", { name: "Open trip" }).click();
  await expect.poll(opened).toEqual(["https://example.com/trip"]);
  expect(await prompts(page)).toEqual([]);

  await ready.getByRole("button", { name: "Docs" }).click();
  await expect.poll(opened).toEqual(["https://example.com/trip", "https://example.com/docs"]);

  await ready.getByRole("button", { name: "Read" }).click();
  await expect.poll(opened).toContain("https://example.com/page");
  await expect.poll(() => prompts(page)).toEqual(['Summarize this page\n\nContext: {"id":7}']);

  // A plain string where an action belongs is the message.
  await ready.getByRole("button", { name: "Plain" }).click();
  await expect.poll(() => prompts(page)).toContain("Just say it");
});

test("an openui block that asks for live data draws without it", async ({ page }) => {
  const errors = pageErrors(page);
  await openReply(page, [
    "root = Stack([head, rows])",
    'head = Heading("Tickets")',
    'data = Query("list_tickets", {}, {rows: []})',
    'rows = List(@Each(data.rows, "t", Row(t.title)))',
  ].join("\n"));

  await expect(page.locator(".dcoderen.agent")).toContainText("Here:");
  // Nothing loads data here, so the block draws with the defaults it names.
  await expect(page.locator('.oui-block[data-openui="ready"]')).toContainText("Tickets");
  await expect(page.locator(".oui-list")).toBeEmpty();
  expect(errors).toEqual([]);
});

test("openui choices take a pick per item, keep picks across tabs, and send them in plain words before the form locks", async ({ page }) => {
  await openReply(page, [
    "root = Stack([form])",
    'form = Form("inbox", [Tabs([Tab("Fastmail", [f1, f2, f3]), Tab("Gmail", [g1])])], "Do it")',
    'f1 = Choice("f1", "Newsletters and promos (9)", ["keep", "archive", "trash"], "archive")',
    'f2 = Choice("f2", "Receipts (5)", ["keep", "archive", "trash"], "keep")',
    'f3 = Choice("f3", "Spam (4)", ["keep", "archive", "trash"], "trash")',
    'g1 = Choice("g1", "Promos (3)", ["keep", "archive", "trash"], "archive")',
  ].join("\n"));

  const ready = page.locator('.oui-block[data-openui="ready"]');
  const receipts = ready.getByRole("radiogroup", { name: "Receipts (5)" });
  const spam = ready.getByRole("radiogroup", { name: "Spam (4)" });

  // The suggestion starts picked and says so.
  await expect(receipts.getByRole("radio", { name: "keep (suggested)" })).toHaveAttribute("aria-checked", "true");

  // A click picks, and the arrow keys move the pick.
  await receipts.getByRole("radio", { name: "trash" }).click();
  await expect(receipts.getByRole("radio", { name: "trash" })).toHaveAttribute("aria-checked", "true");
  await spam.getByRole("radio", { name: "trash" }).focus();
  await page.keyboard.press("ArrowLeft");
  await expect(spam.getByRole("radio", { name: "archive" })).toHaveAttribute("aria-checked", "true");
  await expect(spam.getByRole("radio", { name: "archive" })).toBeFocused();

  // A pick in another tab, and the first tab's picks are still there on the way back.
  await ready.getByRole("tab", { name: "Gmail" }).click();
  await ready.getByRole("radiogroup", { name: "Promos (3)" }).getByRole("radio", { name: "keep" }).click();
  await ready.getByRole("tab", { name: "Fastmail" }).click();
  await expect(receipts.getByRole("radio", { name: "trash" })).toHaveAttribute("aria-checked", "true");

  const sent = "Form inbox:\n- Fastmail: archive Newsletters and promos (9), trash Receipts (5), archive Spam (4)\n- Gmail: keep Promos (3)";
  await ready.getByRole("button", { name: "Do it" }).click();
  await expect.poll(() => prompts(page)).toEqual([sent]);

  // Sent, the form shows what it sent and takes no more picks.
  await expect(ready.getByRole("status")).toContainText("Fastmail: archive Newsletters and promos (9)");
  await expect(ready.getByRole("button", { name: "Do it" })).toHaveCount(0);
  await expect(receipts.getByRole("radio", { name: "keep (suggested)" })).toBeDisabled();
  await ready.getByRole("tab", { name: "Gmail" }).click();
  await expect(ready.getByRole("radiogroup", { name: "Promos (3)" }).getByRole("radio", { name: "keep" })).toHaveAttribute("aria-checked", "true");
});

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

test("openui Image and Map components render photos and interactive pins synced with $state", async ({ page }) => {
  const errors = pageErrors(page);
  const styleUrls: string[] = [];
  const workerStatuses: number[] = [];
  page.on("response", res => {
    if (res.url().includes("maplibre-gl-csp-worker.js")) workerStatuses.push(res.status());
  });
  await page.route("https://tiles.openfreemap.org/**", route => {
    styleUrls.push(route.request().url());
    return route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ version: 8, sources: {}, layers: [] }),
    });
  });
  await page.route("https://cdn.example.test/good.png", route => route.fulfill({ status: 200, contentType: "image/png", body: TINY_PNG }));
  await page.route("https://cdn.example.test/broken.png", route => route.fulfill({ status: 404, body: "" }));

  await openReply(page, [
    "root = Stack([head, map, pics, focus])",
    '$picked = "a1"',
    'places = [{id: "a1", name: "Albatera", detail: "84k EUR", lat: 38.179, lng: -0.869}, {id: "a2", name: "Torrevieja", detail: "138k EUR", lat: 37.978, lng: -0.682}]',
    'head = Heading("Auctions", "Picked: " + $picked)',
    'map = Map(@Each(places, "p", Pin(p.name, p.lat, p.lng, p.detail, "accent", p.id)), $picked, "Costa Blanca", 260)',
    'pics = Grid([Image("https://cdn.example.test/good.png", "Facade", "Street view"), Image("https://cdn.example.test/broken.png", "Missing"), Image("javascript:alert(1)", "Unsafe")], 2)',
    'focus = Button("Focus Albatera", @Set($picked, "a1"))',
  ].join("\n"));

  const ready = page.locator('.oui-block[data-openui="ready"]');
  const opened = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_url").map(call => call.args.url));

  // Valid image loads with caption; broken and unsafe images collapse away.
  await expect(ready.locator(".oui-image")).toHaveCount(1);
  await expect(ready.locator(".oui-image img")).toHaveClass(/on/);
  await expect(ready.locator(".oui-image-cap")).toHaveText("Street view");

  // Map mounts with both pins and initial $picked selected.
  const albateraPin = ready.locator('.oui-map-pin[data-pin-id="a1"]');
  const torreviejaPin = ready.locator('.oui-map-pin[data-pin-id="a2"]');
  await expect(albateraPin).toHaveAttribute("aria-pressed", "true");
  await expect(torreviejaPin).toHaveAttribute("aria-pressed", "false");
  await expect(ready.locator(".oui-map-foot")).toContainText("Albatera");
  await expect(ready.locator(".oui-map-foot")).toContainText("84k EUR");
  await expect(ready).toContainText("Picked: a1");

  // Clicking a pin updates the shared $picked state and footer immediately.
  await torreviejaPin.click({ force: true });
  await expect(torreviejaPin).toHaveAttribute("aria-pressed", "true");
  await expect(albateraPin).toHaveAttribute("aria-pressed", "false");
  await expect(ready).toContainText("Picked: a2");
  await expect(ready.locator(".oui-map-foot")).toContainText("Torrevieja");

  // External @Set($picked, ...) updates the selected pin back on the map.
  await ready.getByRole("button", { name: "Focus Albatera" }).click();
  await expect(albateraPin).toHaveAttribute("aria-pressed", "true");
  await expect(ready).toContainText("Picked: a1");

  // Open in Maps opens via the safe open_url bridge, never navigating the window.
  await ready.getByRole("button", { name: "Open in Maps" }).click();
  await expect.poll(opened).toEqual(["https://maps.apple.com/?ll=38.179000,-0.869000&q=Albatera"]);

  // Switching skins swaps between OpenFreeMap's dark Fiord and light Positron styles.
  await page.evaluate(() => document.documentElement.setAttribute("data-skin", "classic-light"));
  await expect.poll(() => styleUrls.some(url => url.includes("/styles/positron"))).toBe(true);
  await page.evaluate(() => document.documentElement.setAttribute("data-skin", "classic"));
  await expect.poll(() => styleUrls.some(url => url.includes("/styles/fiord"))).toBe(true);
  await expect.poll(() => workerStatuses.length).toBeGreaterThan(0);
  expect(workerStatuses.every(status => status === 200)).toBe(true);
  // Only the intentionally broken 404 test image should log a console error.
  expect(errors.filter(err => !err.includes("404"))).toEqual([]);
});
