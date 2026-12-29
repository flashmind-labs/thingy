import { expect, test, type Locator, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

// What a card in an ordinary chat, and a dashboard, may do without a press. A card can be written
// after the assistant read text of someone else, so what can carry data out asks first.

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const user = { role: "user", text: "Show me", html: "<p>Show me</p>", at: 1, images: [], model: "", thinking: "", copied: false };
const reply = (source: string) => ({ role: "assistant", at: 2, steps: [{ kind: "text", html: `<pre><code class="language-openui">${source.replaceAll("&", "&amp;").replaceAll("<", "&lt;")}</code></pre>` }], replies: [], model: "", cut_short: false, stopped: null, copied: false, read_shared: false });
/// What every query answers here.
const ANSWER = { last: 7, name: "Ana", url: "https://data.example/item", place: "Lisbon", places: [{ name: "Home", latitude: 38.7, longitude: -9.1 }] };
const PIXEL = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIHWP4z8DwHwAFgAI/ScLttAAAAABJRU5ErkJggg==", "base64");

const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);
const requests = async (page: Page) => (await calls(page, "query_dashboard_tool")).map(call => `${String(call.tool)} ${String(call.arguments)}`);
const loads = (card: Locator) => card.getByRole("group", { name: /wants to load data$/ });
const opens = (card: Locator) => card.getByRole("group", { name: "This card wants to open a page" });
const sends = (card: Locator) => card.getByRole("group", { name: "This card wants to send a message as you" });
async function press(card: Locator, name: string | RegExp) {
  await expect(card.getByRole("button", { name })).toBeVisible();
  // What just came takes no press for a moment.
  await expect(card.locator("xpath=(ancestor-or-self::*|descendant::*)[@data-settling]")).toHaveCount(0);
  await card.getByRole("button", { name }).click();
}

async function openCard(page: Page, lines: string[]) {
  await page.route("https://pictures.example/**", route => route.fulfill({ body: PIXEL, contentType: "image/png" }));
  await openDesktop(page, { status: linked, list_sessions: [{ id: "chat-0", title: "My chat", pinned: false, updated_at: 2, archived: false, unread: false }], open_session: [user, reply(lines.join("\n"))], session_agents: [], session_files: [], session_sources: [], query_dashboard_tool: JSON.stringify(ANSWER) });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-0" } }));
  const card = page.locator('.oui-block[data-openui="ready"]');
  await expect(card).toBeVisible();
  return card;
}

test("reads of the user's own data, prices and a request that stands in the card load at once", async ({ page }) => {
  const card = await openCard(page, [
    "root = Stack([a, b, c, d])", 'folder = "inbox"', 'price = Query("stock_quote", {symbol: "AAPL"}, {last: 0})', 'places = Query("list_places", {}, {places: []})', 'mail = Query("GMAIL_FETCH_EMAILS", {query: "is:unread", label: folder}, {name: ""})',
    'a = Text("Price " + price.last)', 'b = Text("Places " + @Count(places.places))', 'c = Text("From " + mail.name)', 'd = Button("Again", @Run(mail))',
  ]);
  await expect(card).toContainText("Price 7");
  await expect(card).toContainText("Places 1");
  await expect(card).toContainText("From Ana");
  await expect(loads(card)).toHaveCount(0);
  expect((await requests(page)).sort()).toEqual(['GMAIL_FETCH_EMAILS {"query":"is:unread","label":"inbox"}', "list_places {}", 'stock_quote {"symbol":"AAPL"}']);
  await card.getByRole("button", { name: "Again" }).click();
  await expect.poll(async () => (await requests(page)).length).toBe(4);
});

test("a price loads at once for a symbol from a field too", async ({ page }) => {
  const card = await openCard(page, ["root = Stack([pick, a])", '$symbol = "AAPL"', 'pick = Select("symbol", "Symbol", ["AAPL", "MSFT"], $symbol)', 'price = Query("stock_quote", {symbol: $symbol}, {last: 0})', 'a = Text("Price " + price.last)']);
  await card.getByLabel("Symbol").selectOption("MSFT");
  await expect.poll(() => requests(page)).toContain('stock_quote {"symbol":"MSFT"}');
  await expect(loads(card)).toHaveCount(0);
});

test("a request to a web address waits for a press that names the host, and a yes covers its refresh", async ({ page }) => {
  await page.clock.install();
  const card = await openCard(page, ["root = Stack([a])", 'data = Query("fetch_json", {url: "https://news.example/today"}, {last: 0}, 1)', 'a = Text("News " + data.last)']);
  await expect(loads(card)).toContainText("https://news.example/today");
  // The query repeats meanwhile, and is still one question.
  await page.clock.runFor(5_000);
  expect(await requests(page)).toEqual([]);
  await press(card, "Load from news.example");
  await expect(card).toContainText("News 7");
  expect(await requests(page)).toHaveLength(1);
  await page.clock.runFor(2_500);
  expect((await requests(page)).length).toBeGreaterThan(1);
  await expect(loads(card)).toHaveCount(0);

  // A card that changed is another card.
  const before = (await requests(page)).length;
  await page.evaluate(turns => { window.__navigation.respond("open_session", turns); window.__navigation.emit("sessions-changed", "chat-0"); }, [user, reply('root = Stack([a])\ndata = Query("fetch_json", {url: "https://news.example/today"}, {last: 0})\na = Text("Latest " + data.last)')]);
  await expect(card).toContainText("Latest 0");
  await expect(loads(card)).toBeVisible();
  expect(await requests(page)).toHaveLength(before);
});

for (const [what, lines, asked] of [
  ["a value of another query", ['found = Query("NOTES_SEARCH", {q: who.name}, {last: 0})'], 'NOTES_SEARCH {"q":"Ana"}'],
  ["such a value through another line", ["said = who.name", 'found = Query("NOTES_SEARCH", {q: said}, {last: 0})'], 'NOTES_SEARCH {"q":"Ana"}'],
  ["a value of a field", ['found = Query("NOTES_SEARCH", {q: $word}, {last: 0})'], 'NOTES_SEARCH {"q":"tax"}'],
  ["a tool that a query names", ['found = Query("NOTES_" + who.name, {q: "tax"}, {last: 0})'], 'NOTES_Ana {"q":"tax"}'],
] as const) test(`a connected tool given ${what} waits for a press`, async ({ page }) => {
  const card = await openCard(page, ["root = Stack([word, a])", '$word = ""', 'who = Query("GMAIL_GET_PROFILE", {}, {name: ""})', ...lines, 'word = Input("word", "Word", $word)', 'a = Text("Found " + found.last + who.name)']);
  await card.getByLabel("Word").fill("tax");
  const [tool] = asked.split(" ");
  await expect(loads(card)).toContainText(asked);
  await expect(card).toContainText("Ana");
  expect(await requests(page)).not.toContain(asked);
  await press(card, /^Load from Notes/);
  await expect.poll(() => requests(page)).toContain(asked);
  expect(tool).toMatch(/^NOTES_/);
});

test("a fixed address opens at one press and shows its host, and one that holds or depends on data shows whole first", async ({ page }) => {
  const card = await openCard(page, [
    "root = Stack([fixed, row, both, held, picked, typed, field])", '$word = "x"', 'data = Query("GMAIL_GET_PROFILE", {}, {last: 0, name: ""})', 'base = "https://pages.example/"',
    'fixed = Link("The page", base + "a")', 'row = List(@Each([{n: "Lamp", u: "https://shop.example/lamp"}], "p", ProductRow(p.n, p.u, "A subtitle")))', 'both = Button("Go", @OpenUrl("https://pages.example/b"))',
    'held = Link("More", base + "c?q=" + data.name)', 'picked = Link("Either", data.last == 7 ? "https://pages.example/seven" : "https://pages.example/none")', 'field = Input("word", "Word", $word)', 'typed = Link("Typed", base + "d?q=" + $word)',
  ]);
  await expect(card.getByRole("button", { name: "The page" })).toContainText("pages.example");
  await expect(card.getByRole("button", { name: "Lamp" })).toContainText("shop.example");
  await expect(card.getByRole("button", { name: "Go" })).toContainText("pages.example");
  for (const name of ["The page", "Lamp", "Go"]) await card.getByRole("button", { name }).click();
  const fixed = ["https://pages.example/a", "https://shop.example/lamp", "https://pages.example/b"].map(url => ({ url }));
  await expect.poll(() => calls(page, "open_url")).toEqual(fixed);

  await card.getByLabel("Word").fill("tax");
  for (const [name, address] of [["More", "https://pages.example/c?q=Ana"], ["Either", "https://pages.example/seven"], ["Typed", "https://pages.example/d?q=tax"]]) {
    await card.getByRole("button", { name }).click();
    await expect(opens(card)).toContainText(address);
    expect(await calls(page, "open_url")).toEqual(fixed);
    await press(card, "Cancel");
  }
  await card.getByRole("button", { name: "More" }).click();
  await press(card, "Open pages.example");
  await expect.poll(() => calls(page, "open_url")).toEqual([...fixed, { url: "https://pages.example/c?q=Ana" }]);
});

test("without a query, a fixed address that a field brings up opens at one press", async ({ page }) => {
  const card = await openCard(page, ["root = Stack([pick, shown])", '$city = "Porto"', 'pick = Select("city", "City", ["Porto", "Faro"], $city)', 'shown = $city == "Faro" ? Link("Faro", "https://pages.example/faro") : Link("Porto", "https://pages.example/porto")']);
  await card.getByLabel("City").selectOption("Faro");
  await card.getByRole("button", { name: "Faro" }).click();
  await expect.poll(() => calls(page, "open_url")).toEqual([{ url: "https://pages.example/faro" }]);
});

test("a message goes at one press only when it is the button's own fixed words", async ({ page }) => {
  const card = await openCard(page, ["root = Stack([same, plain, other, data, form])", 'who = Query("GMAIL_GET_PROFILE", {}, {name: ""})', 'same = Button("Show my week", @ToAssistant("Show my week"))', 'plain = Button("And next week")', 'other = Button("Not now", @ToAssistant("Show my week"))', "data = Button(who.name, @ToAssistant(who.name))", 'form = Form("trip", [Input("city", "City", "")], "Book")']);
  const sent = async () => (await calls(page, "send_prompt")).map(call => call.message);
  await expect(card.getByRole("button", { name: "Ana" })).toBeVisible();

  // Its words are another button's, but not its own.
  await card.getByRole("button", { name: "Not now" }).click();
  await expect(sends(card)).toContainText("Show my week");
  await press(card, "Cancel");
  await card.getByRole("button", { name: "Ana" }).click();
  await expect(sends(card)).toContainText("Ana");
  await press(card, "Cancel");
  await card.getByLabel("City").fill("Faro");
  await card.getByRole("button", { name: "Book" }).click();
  await expect(sends(card)).toContainText("Form trip:");
  await expect(sends(card)).toContainText("- city: Faro");
  expect(await sent()).toEqual([]);
  await press(card, "Send this message");
  await expect.poll(sent).toEqual(["Form trip:\n- city: Faro"]);

  await card.getByRole("button", { name: "Show my week" }).click();
  await expect.poll(sent).toEqual(["Form trip:\n- city: Faro", "Show my week"]);
  await card.getByRole("button", { name: "And next week" }).click();
  await expect.poll(sent).toHaveLength(3);
});

test("a picture waits for a click only when its address holds data", async ({ page }) => {
  const asked: string[] = [];
  page.on("request", request => { if (request.url().startsWith("https://pictures.example/")) asked.push(request.url()); });
  const card = await openCard(page, ["root = Stack([a, b, c])", 'who = Query("GMAIL_GET_PROFILE", {}, {name: ""})', 'a = Image("https://pictures.example/fixed.png", "Fixed")', 'b = Image("https://pictures.example/p.png?q=" + who.name, "Held")', 'c = ProductRow("Lamp", "https://shop.example/lamp", "", "", "https://pictures.example/r.png?q=" + who.name)']);
  await expect(card.getByRole("img", { name: "Fixed" })).toHaveClass(/on/);
  await expect(card.getByRole("button", { name: /^Load picture: pictures.example\/(p|r).png\?q=Ana/ })).toHaveCount(2);
  await page.waitForLoadState("networkidle");
  expect(asked.filter(url => url.includes("Ana"))).toEqual([]);
  await press(card, /^Load picture: pictures.example\/p.png/);
  await expect.poll(() => asked).toContain("https://pictures.example/p.png?q=Ana");
});

test("fixed pictures of a card with data load at once, whatever the data unfolds", async ({ page }) => {
  const asked: string[] = [];
  page.on("request", request => { if (request.url().startsWith("https://pictures.example/")) asked.push(request.url().slice("https://pictures.example/".length)); });
  await openCard(page, ["root = Stack([a, b, c])", 'data = Query("fetch_json", {url: "https://news.example/a"}, {last: 0})', 'a = Section("One", [Image("https://pictures.example/one.png")], data.last == 7)', 'b = Section("Two", [Image("https://pictures.example/two.png")], data.last == 8)', 'c = Text("Shown")']);
  await expect.poll(() => [...asked].sort()).toEqual(["one.png", "two.png"]);
});

test("a picture that data picks waits, also when a link has its address", async ({ page }) => {
  const asked: string[] = [];
  page.on("request", request => { if (request.url().startsWith("https://pictures.example/")) asked.push(request.url()); });
  const card = await openCard(page, ["root = Stack([a, b])", 'data = Query("GMAIL_GET_PROFILE", {}, {last: 0})', 'a = Link("Chart", "https://pictures.example/seven.png")', 'b = Image(data.last == 7 ? "https://pictures.example/seven.png" : "https://pictures.example/none.png", "Shown")']);
  await expect(card.getByRole("button", { name: "Load picture: pictures.example/seven.png, Shown" })).toBeVisible();
  await page.waitForLoadState("networkidle");
  expect(asked).toEqual(["https://pictures.example/none.png"]);
});

test("a tool's name that is not plain never loads by itself", async ({ page }) => {
  const card = await openCard(page, ["root = Stack([a])", 'data = Query("fetch_json ", {url: "https://news.example/a"}, {last: 0})', 'a = Text("News " + data.last)']);
  await expect(card).toContainText("1 request cannot be read, so it is not loaded.");
  expect(await requests(page)).toEqual([]);
});

test("Open in Maps shows the address first when the pin came from data", async ({ page }) => {
  const card = await openCard(page, ["root = Stack([mine, theirs])", 'data = Query("list_places", {}, {places: []})', '$one = "Museum"', '$two = "Home"', 'mine = Map([Pin("Museum", 38.72, -9.14)], $one)', 'theirs = Map(@Each(data.places, "p", Pin(p.name, p.latitude, p.longitude)), $two)']);
  const open = card.getByRole("button", { name: "Open in Maps" });
  await expect(open).toHaveCount(2);
  await open.first().click();
  await expect.poll(() => calls(page, "open_url")).toHaveLength(1);
  await open.last().click();
  await expect(opens(card)).toContainText("38.7");
  expect(await calls(page, "open_url")).toHaveLength(1);
});

test("what a button runs asks as a query does", async ({ page }) => {
  const card = await openCard(page, ["root = Stack([word, go])", '$word = ""', 'word = Input("word", "Word", $word)', 'found = Mutation("NOTES_SEARCH", {q: $word})', 'go = Button("Find", @Run(found))']);
  await card.getByLabel("Word").fill("tax");
  await card.getByRole("button", { name: "Find" }).click();
  await expect(loads(card)).toContainText('NOTES_SEARCH {"q":"tax"}');
  expect(await requests(page)).toEqual([]);
  await press(card, /^Load from Notes/);
  await expect.poll(() => requests(page)).toEqual(['NOTES_SEARCH {"q":"tax"}']);
});

const board = (source: string, more = {}) => ({ id: "dash", title: "Watch", description: "", source, format: "openui", chat_id: null, created_at: "2026-12-21T18:00:00Z", updated_at: "2026-12-21T18:05:00Z", ...more });
async function openBoard(page: Page, dashboard: ReturnType<typeof board>) {
  await page.evaluate(found => { window.__navigation.respond("list_dashboards", [found]); window.__navigation.respond("get_dashboard", found); }, dashboard);
  await page.locator(".cc-grp.dashboards").getByRole("button", { name: "Watch" }).click();
  return page.locator(".dash-page");
}
const again = async (page: Page) => { await page.reload(); await page.waitForFunction(() => window.__navigation.ready()); };

test("a saved dashboard asks once for each request, also after a restart", async ({ page }) => {
  await page.clock.install();
  const news = (path: string) => board(`root = Stack([a])\ndata = Query("fetch_json", {url: "https://news.example/${path}"}, {last: 0}, 60)\na = Text("News " + data.last)`);
  await openDesktop(page, { status: linked, list_dashboards: [news("today")], get_dashboard: news("today"), query_dashboard_tool: JSON.stringify(ANSWER) });
  let shown = await openBoard(page, news("today"));
  await expect(loads(shown)).toContainText("This dashboard can repeat the same request without asking.");
  await page.clock.runFor(1_500);
  await press(shown, "Load from news.example");
  await expect(shown).toContainText("News 7");
  await page.clock.runFor(61_000);
  await expect.poll(async () => (await requests(page)).length).toBeGreaterThan(1);

  await again(page);
  shown = await openBoard(page, news("today"));
  await expect(shown).toContainText("News 7");
  await expect(loads(shown)).toHaveCount(0);

  // Another address is another request.
  await again(page);
  shown = await openBoard(page, news("later"));
  await expect(loads(shown)).toContainText("https://news.example/later");
  await expect(shown).toContainText("News 0");
});

test("a web page dashboard asks once before it reads the user's data, and again once it was saved anew", async ({ page }) => {
  await page.route("https://board.test/**", route => route.fulfill({ contentType: "text/html", body: '<p id="data"></p><script>addEventListener("message", e => { if (e.data.kind === "thingy-answer") document.getElementById("data").textContent = e.data.json; }); parent.postMessage({ kind: "thingy-data", call: 1, name: "sales" }, "*")</script>' }));
  const first = board("", { format: "html" }), saved = board("", { format: "html", updated_at: "2026-12-22T08:00:00Z" });
  await openDesktop(page, { status: linked, list_dashboards: [first], get_dashboard: first, open_dashboard_page: "https://board.test/key/index.html", query_dashboard_data: '"42"' });
  const asks = page.getByRole("group", { name: "This dashboard wants to read your data" }), data = page.frameLocator("iframe.dash-frame").locator("#data");
  await openBoard(page, first);
  await expect(asks).toContainText("sales");
  await expect(asks).toContainText("It is a web page: it can send what it reads to any address.");
  expect(await calls(page, "query_dashboard_data")).toEqual([]);
  await press(page.locator(".dash-page"), "Let it read this");
  await expect(data).toHaveText('"42"');

  await again(page);
  await openBoard(page, first);
  await expect(data).toHaveText('"42"');
  await expect(asks).toHaveCount(0);

  await again(page);
  await openBoard(page, saved);
  await expect(asks).toBeVisible();
  expect(await calls(page, "query_dashboard_data")).toEqual([]);
});
