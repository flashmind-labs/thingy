import { expect, test, type Locator, type Page } from "@playwright/test";
import { openDesktop, startReply } from "./harness.ts";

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
  await page.evaluate(turns => { window.__navigation.respond("open_session", turns); window.__navigation.emit("sessions-changed", "chat-0"); }, [user, reply('root = Stack([a])\ndata = Query("fetch_json", {url: "https://news.example/today"}, {last: 0})\na = Text("Latest " + data.last)')]);
  await expect(card).toContainText("Latest 0");
  await expect(loads(card)).toBeVisible();
  const before = (await requests(page)).length;
  await page.clock.runFor(2_500);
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

test("a message to the user's own assistant goes at one press", async ({ page }) => {
  const card = await openCard(page, ["root = Stack([other, data, form])", 'who = Query("GMAIL_GET_PROFILE", {}, {name: ""})', 'other = Button("Next week", @ToAssistant("Show my next week"))', 'data = Button("Write", @ToAssistant("Write to " + who.name))', 'form = Form("trip", [Input("city", "City", "")], "Book")']);
  const sent = async () => (await calls(page, "send_prompt")).map(call => call.message);
  await expect.poll(() => requests(page)).toHaveLength(1);
  await card.getByLabel("City").fill("Faro");
  await card.getByRole("button", { name: "Book" }).click();
  await expect.poll(sent).toEqual(["Form trip:\n- city: Faro"]);
  await expect(card).toContainText("Sent");
  await card.getByRole("button", { name: "Next week" }).click();
  await expect.poll(sent).toEqual(["Form trip:\n- city: Faro", "Show my next week"]);
  await card.getByRole("button", { name: "Write" }).click();
  await expect.poll(sent).toEqual(["Form trip:\n- city: Faro", "Show my next week", "Write to Ana"]);
  await expect(sends(card)).toHaveCount(0);
});

const asksForPictures = (card: Locator) => card.getByRole("group", { name: /wants to load pictures$/ });
/// The pictures that were asked of an outside host.
async function pictures(page: Page, answer: "a picture" | "not found" | "no connection" = "a picture") {
  const reached: string[] = [];
  await page.route("https://pictures.example/**", route => {
    reached.push(route.request().url().slice("https://pictures.example/".length));
    if (answer === "no connection") return route.abort("connectionreset");
    return route.fulfill(answer === "not found" ? { status: 404, body: "" } : { body: PIXEL, contentType: "image/png" });
  });
  return reached;
}

for (const answer of ["a picture", "not found", "no connection"] as const) test(`a card that loads the user's data asks for no picture before a press, when the host sends ${answer}`, async ({ page }) => {
  const reached = await pictures(page, answer), card = await openCard(page, [
    "root = Stack([seen, a, b, c, d])", 'mail = Query("GMAIL_GET_PROFILE", {}, {last: 0, name: ""})', 'seen = Text("From " + mail.name)',
    'one = Image("https://pictures.example/one.png", "One", "", 80)', "a = mail.last == 7 ? Card([one]) : Stack([one])", 'b = Image("https://pictures.example/two.png", "Two", "", 80)', 'c = Section("More", [Image("https://pictures.example/three.png", "Three", "", 80)], mail.last == 7)',
    'd = ProductRow("Lamp", "https://shop.example/lamp", "", "", "https://pictures.example/lamp.png")',
  ]);
  await expect(card).toContainText("From Ana");
  await expect(asksForPictures(card)).toContainText("4 pictures from pictures.example");
  await page.waitForLoadState("networkidle");
  expect(reached).toEqual([]);

  // One press is for all of them.
  await press(card, "Load pictures from pictures.example");
  await expect.poll(() => new Set(reached)).toEqual(new Set(["one.png", "two.png", "three.png", "lamp.png"]));
  await expect(asksForPictures(card)).toHaveCount(0);
});

test("a picture whose address holds the user's data says so, also after a yes for the others", async ({ page }) => {
  const reached = await pictures(page), card = await openCard(page, ["root = Stack([a, b, word])", '$word = ""', 'word = Input("word", "Word", $word)', 'who = Query("GMAIL_GET_PROFILE", {}, {name: ""})', 'a = Image("https://pictures.example/fixed.png", "Fixed", "", 80)', 'b = $word == "" ? Text("None") : Image("https://pictures.example/p.png?q=" + who.name + $word, "Held")']);
  await expect(asksForPictures(card)).toContainText("1 picture from pictures.example");
  await expect(asksForPictures(card)).toContainText("The host can learn from these pictures what your data says.");
  await expect(asksForPictures(card)).not.toContainText("hold your data");
  await press(card, "Load pictures from pictures.example");
  await expect.poll(() => reached).toEqual(["fixed.png"]);

  await card.getByLabel("Word").fill("x");
  await expect(asksForPictures(card)).toContainText("https://pictures.example/p.png?q=Anax");
  await expect(asksForPictures(card)).toContainText("These addresses hold your data");
  expect(reached).toEqual(["fixed.png"]);
  await press(card, "Load pictures from pictures.example");
  await expect.poll(() => reached).toEqual(["fixed.png", "p.png?q=Anax"]);
});

const answers = (page: Page, value: unknown) => page.evaluate(json => { window.__navigation.respond("query_dashboard_tool", json); }, JSON.stringify(value));
const numbered = (from: number, count: number) => ({ items: Array.from({ length: count }, (_, index) => ({ n: from + index })) });
/// A row of small pictures, one for each number that the query answers.
const ROW = ['data = Query("GMAIL_GET_PROFILE", {}, {items: []}, 60)', 'row = Grid(@Each(data.items, "item", ProductRow("Item " + item.n, "", "", "", "https://pictures.example/i.png?n=" + item.n)))'];

test("a yes for a picture that holds data is not one for the address a button makes of it", async ({ page }) => {
  const reached = await pictures(page), card = await openCard(page, ["root = Stack([picture, go])", "$more = false", 'data = Query("GMAIL_GET_PROFILE", {}, {last: 0, name: ""})', 'picture = Image("https://pictures.example/p.png?q=" + ($more ? data.name : data.last), "Held", "", 80)', 'go = Button("Next", @Set($more, true))']);
  await expect(asksForPictures(card)).toContainText("https://pictures.example/p.png?q=7");
  await press(card, "Load pictures from pictures.example");
  await expect.poll(() => reached).toEqual(["p.png?q=7"]);

  await card.getByRole("button", { name: "Next" }).click();
  await expect(asksForPictures(card)).toContainText("https://pictures.example/p.png?q=Ana");
  await page.waitForLoadState("networkidle");
  expect(reached).toEqual(["p.png?q=7"]);
  await press(card, "Load pictures from pictures.example");
  await expect.poll(() => reached).toEqual(["p.png?q=7", "p.png?q=Ana"]);
});

test("a refresh that brings a new picture address asks for that one, and the pictures allowed before stay", async ({ page }) => {
  await page.clock.install();
  const reached = await pictures(page), card = await openCard(page, ["root = Stack([word, row])", 'word = Input("word", "Word", "")', ...ROW]);
  await answers(page, numbered(1, 2));
  await page.clock.runFor(61_000);
  await expect(asksForPictures(card)).toContainText("https://pictures.example/i.png?n=2");
  await page.clock.runFor(1_500);
  await press(card, "Load pictures from pictures.example");
  await expect.poll(() => [...reached].sort()).toEqual(["i.png?n=1", "i.png?n=2"]);
  const stays = card.locator('img[src="https://pictures.example/i.png?n=2"]');
  await expect(stays).toBeVisible();

  await card.getByLabel("Word").fill("half");
  await answers(page, { items: [{ n: 1 }, { n: 2 }, { n: 3 }] });
  await stays.evaluate(img => { img.setAttribute("data-identity", "kept"); });
  await page.clock.runFor(61_000);
  await expect(asksForPictures(card)).toContainText("https://pictures.example/i.png?n=3");
  await expect(asksForPictures(card).getByRole("listitem")).toHaveCount(1);
  await expect(stays).toBeVisible();
  await expect(stays).toHaveAttribute("data-identity", "kept");
  await expect(card.getByLabel("Word")).toBeFocused();
  await page.waitForLoadState("networkidle");
  expect(reached).not.toContain("i.png?n=3");

  // A yes for the new one takes none back.
  await page.clock.runFor(1_500);
  await press(card, "Load pictures from pictures.example");
  await expect.poll(() => reached).toContain("i.png?n=3");
  await expect(asksForPictures(card)).toHaveCount(0);
  await expect(stays).toHaveAttribute("data-identity", "kept");
  expect(reached.filter(path => path === "i.png?n=2")).toHaveLength(1);
});

test("twenty picture addresses that hold data are one question and one press, and the next one asks", async ({ page }) => {
  await page.clock.install();
  const reached = await pictures(page), card = await openCard(page, ["root = Stack([head, row])", 'head = Text("Items")', ...ROW]);
  await answers(page, numbered(1, 20));
  await page.clock.runFor(61_000);
  await expect(asksForPictures(card).getByRole("listitem")).toHaveCount(20);
  const load = card.getByRole("button", { name: "Load pictures from pictures.example" });
  await expect(load).toBeDisabled();
  await card.getByRole("button", { name: /^Show all/ }).click();
  await page.clock.runFor(1_500);
  await press(card, "Load pictures from pictures.example");
  await expect(asksForPictures(card)).toHaveCount(0);
  await expect(card.locator('img[src^="https://pictures.example/i.png?n="]')).toHaveCount(20);

  await answers(page, numbered(1, 21));
  await page.clock.runFor(61_000);
  await expect(asksForPictures(card).getByRole("listitem")).toHaveText(["https://pictures.example/i.png?n=21"]);
  await page.waitForLoadState("networkidle");
  expect(reached).not.toContain("i.png?n=21");
});

for (const [what, query] of [["no query", ""], ["only prices", 'price = Query("stock_quote", {symbol: "AAPL"}, {last: 0})']]) test(`a card with ${what} loads its fixed pictures as before`, async ({ page }) => {
  const reached = await pictures(page), card = await openCard(page, ["root = Stack([a, b, word])", '$word = "x"', query, 'word = Input("word", "Word", $word)', 'a = Image("https://pictures.example/fixed.png", "Fixed", "", 80)', 'b = Image("https://pictures.example/p.png?q=" + $word, "Typed", "", 80)']);
  await expect.poll(() => reached).toEqual(expect.arrayContaining(["fixed.png", "p.png?q=x"]));
  await card.getByLabel("Word").fill("tax");
  await expect(card.getByRole("button", { name: "Load picture: pictures.example/p.png?q=tax, Typed" })).toBeVisible();
  await expect(asksForPictures(card)).toHaveCount(0);
});

test("a card that is still being written loads no picture until it is whole", async ({ page }) => {
  const reached = await pictures(page);
  await openDesktop(page, { status: linked, open_session: [], session_agents: [], session_files: [], session_sources: [], query_dashboard_tool: JSON.stringify(ANSWER) });
  const send = await startReply(page, "Show me"), text = (lines: string[], streaming: boolean) => ({ kind: "text", segment: 0, html: `<pre><code class="language-openui${streaming ? "-streaming" : ""}">${lines.join("\n")}</code></pre>` });
  const lines = ["root = Stack([a, b])", 'a = Image("https://pictures.example/one.png", "One", "", 80)', 'b = Text("From " + who.name)'];
  await send(text(lines, true));
  await expect(page.locator('.oui-block[data-openui="streaming"]')).toContainText("From");
  await send(text([...lines, 'who = Query("GMAIL_GET_PROFILE", {}, {name: ""})'], false));
  const card = page.locator('.oui-block[data-openui="ready"]');
  await expect(asksForPictures(card)).toBeVisible();
  await expect(card).toContainText("From Ana");
  expect(reached).toEqual([]);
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

test("a saved dashboard asks once for the pictures of a host, also after a restart", async ({ page }) => {
  const shows = board('root = Stack([a, b])\nwho = Query("GMAIL_GET_PROFILE", {}, {name: ""})\na = Text("From " + who.name)\nb = Image("https://pictures.example/one.png", "One", "", 80)');
  const reached = await pictures(page);
  await openDesktop(page, { status: linked, list_dashboards: [shows], get_dashboard: shows, query_dashboard_tool: JSON.stringify(ANSWER) });
  let shown = await openBoard(page, shows);
  await expect(shown).toContainText("From Ana");
  expect(reached).toEqual([]);
  await press(shown, "Load pictures from pictures.example");
  await expect.poll(() => reached).toEqual(["one.png"]);

  await again(page);
  shown = await openBoard(page, shows);
  await expect.poll(() => reached).toEqual(["one.png", "one.png"]);
  await expect(asksForPictures(shown)).toHaveCount(0);
});

test("a dashboard that changed asks for its pictures again", async ({ page }) => {
  const shows = (title: string) => board(`root = Stack([a, b, c])\nwho = Query("GMAIL_GET_PROFILE", {}, {name: ""})\na = Text("${title} " + who.name)\nb = Image("https://pictures.example/one.png", "One", "", 80)\nc = Image("https://pictures.example/p.png?q=" + who.name, "Held", "", 80)`);
  const reached = await pictures(page), first = shows("From"), changed = shows("Mail of");
  await openDesktop(page, { status: linked, list_dashboards: [first], get_dashboard: first, query_dashboard_tool: JSON.stringify(ANSWER) });
  let shown = await openBoard(page, first);
  await expect(asksForPictures(shown)).toContainText("p.png?q=Ana");
  await press(shown, "Load pictures from pictures.example");
  await expect.poll(() => [...reached].sort()).toEqual(["one.png", "p.png?q=Ana"]);

  await again(page);
  shown = await openBoard(page, first);
  // The browser can hold a picture from before, so what shows counts and not what was asked for.
  const drawn = shown.locator('img.on[src^="https://pictures.example/"]');
  await expect(drawn).toHaveCount(2);
  await expect(asksForPictures(shown)).toHaveCount(0);

  await again(page);
  const before = reached.length;
  shown = await openBoard(page, changed);
  await expect(shown).toContainText("Mail of Ana");
  await expect(asksForPictures(shown)).toContainText("1 picture from pictures.example");
  await expect(asksForPictures(shown)).toContainText("p.png?q=Ana");
  await page.waitForLoadState("networkidle");
  await expect(drawn).toHaveCount(0);
  expect(reached).toHaveLength(before);
});

test("a yes for a host that an earlier version kept does not count", async ({ page }) => {
  const shows = board('root = Stack([a, b])\nwho = Query("GMAIL_GET_PROFILE", {}, {name: ""})\na = Text("From " + who.name)\nb = Image("https://pictures.example/one.png", "One", "", 80)');
  const reached = await pictures(page);
  await openDesktop(page, { status: linked, list_dashboards: [shows], get_dashboard: shows, query_dashboard_tool: JSON.stringify(ANSWER) });
  await page.evaluate(() => { localStorage.setItem("thingy.dashboardRequests", JSON.stringify({ dash: [false, true].map(holding => JSON.stringify(["pictures", "pictures.example", holding])) })); });
  await again(page);
  await expect(asksForPictures(await openBoard(page, shows))).toContainText("1 picture from pictures.example");
  expect(reached).toEqual([]);
});

test("a web page dashboard that was saved anew meanwhile asks again before it reads", async ({ page }) => {
  await page.route("https://board.test/**", route => route.fulfill({ contentType: "text/html", body: '<p id="data"></p><button onclick="ask()">Ask</button><script>let calls = 0; const ask = () => parent.postMessage({ kind: "thingy-data", call: ++calls, name: "sales" }, "*"); addEventListener("message", e => { if (e.data.kind === "thingy-answer") document.getElementById("data").textContent = e.data.json + calls; }); ask()</script>' }));
  const first = board("", { format: "html" }), saved = board("", { format: "html", updated_at: "2026-12-22T08:00:00Z" });
  await openDesktop(page, { status: linked, list_dashboards: [first], get_dashboard: first, open_dashboard_page: "https://board.test/key/index.html", query_dashboard_data: '"42"' });
  const shown = await openBoard(page, first), asks = page.getByRole("group", { name: "This dashboard wants to read your data" }), frame = page.frameLocator("iframe.dash-frame");
  await expect(asks).toBeVisible();
  await page.evaluate(now => { window.__navigation.respond("get_dashboard", now); }, saved);
  await press(shown, "Let it read this");
  // The yes was for the one before.
  await expect.poll(async () => (await calls(page, "get_dashboard")).length).toBeGreaterThan(1);
  await expect(asks).toBeVisible();
  expect(await calls(page, "query_dashboard_data")).toEqual([]);
  await press(shown, "Let it read this");
  await expect(frame.locator("#data")).toHaveText('"42"1');
  await page.evaluate(now => { window.__navigation.respond("get_dashboard", now); }, { ...saved, updated_at: "2026-12-23T08:00:00Z" });
  await frame.getByRole("button", { name: "Ask" }).click();
  await expect(asks).toBeVisible();
  expect(await calls(page, "query_dashboard_data")).toHaveLength(1);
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

const cards = (...lines: string[]) => ["root = Stack([picks])", ...lines];
const found = (page: Page, url: string) => page.evaluate(url => { window.__navigation.respond("find_picture", url); }, url);

test("a card to pick from opens its fixed addresses at one press and shows their hosts", async ({ page }) => {
  const card = await openCard(page, cards("picks = Cards([cafe, film])", 'cafe = PlaceCard("Corner Cafe", "https://cafe.example", {address: "Main Street 5", booking: "https://book.example/now"})', 'film = MediaCard("A Film", "https://film.example/a", {watch: "Example TV", watchUrl: "https://tv.example/a"})'));
  for (const [name, host] of [["Corner Cafe", "maps.apple.com"], ["Book", "book.example"], ["A Film", "film.example"], ["Open Example TV", "tv.example"]]) {
    await expect(card.getByRole("button", { name })).toContainText(host);
    await card.getByRole("button", { name }).click();
  }
  await expect.poll(async () => (await calls(page, "open_url")).map(call => call.url)).toEqual(["https://maps.apple.com/?q=Corner+Cafe%2C+Main+Street+5", "https://book.example/now", "https://film.example/a", "https://tv.example/a"]);
  await expect(opens(card)).toHaveCount(0);
});

test("a card to pick from that loads the user's data asks before it gets or looks for a picture", async ({ page }) => {
  const reached = await pictures(page);
  const card = await openCard(page, cards("picks = Cards([lamp, more])", 'mail = Query("GMAIL_GET_PROFILE", {}, {name: ""})', 'lamp = ProductCard("Lamp", "https://shop.example/lamp", {store: "For " + mail.name, image: "https://pictures.example/lamp.png"})', 'more = ProductCard("More", "https://shop.example/more?q=" + mail.name)'));
  await found(page, "https://pictures.example/found.png");
  await expect(card).toContainText("For Ana");
  await expect(asksForPictures(card)).toContainText("1 picture from pictures.example");
  await expect(asksForPictures(card)).toContainText("https://shop.example/more?q=Ana");
  await page.waitForLoadState("networkidle");
  expect([reached, await calls(page, "find_picture")]).toEqual([[], []]);
  await press(card, "Load pictures from pictures.example, shop.example");
  await expect.poll(() => [...reached].sort()).toEqual(["found.png", "lamp.png"]);
  expect(await calls(page, "find_picture")).toEqual([{ title: "More", url: "https://shop.example/more?q=Ana" }]);

  await card.getByRole("button", { name: /^More/ }).click();
  await expect(opens(card)).toContainText("https://shop.example/more?q=Ana");
  expect(await calls(page, "open_url")).toEqual([]);
});
