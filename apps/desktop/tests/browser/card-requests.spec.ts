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

test("a connected tool given a value of another query waits for a press", async ({ page }) => {
  const asked = 'NOTES_SEARCH {"q":"Ana"}';
  const card = await openCard(page, ["root = Stack([word, a])", '$word = ""', 'who = Query("GMAIL_GET_PROFILE", {}, {name: ""})', 'found = Query("NOTES_SEARCH", {q: who.name}, {last: 0})', 'word = Input("word", "Word", $word)', 'a = Text("Found " + found.last + who.name)']);
  await card.getByLabel("Word").fill("tax");
  await expect(loads(card)).toContainText(asked);
  await expect(card).toContainText("Ana");
  expect(await requests(page)).not.toContain(asked);
  await press(card, /^Load from Notes/);
  await expect.poll(() => requests(page)).toContain(asked);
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

const asksForPictures = (card: Locator) => card.getByRole("group", { name: /wants to load pictures$/ });
/// The pictures that were asked of an outside host.
async function pictures(page: Page) {
  const reached: string[] = [];
  await page.route("https://pictures.example/**", route => {
    reached.push(route.request().url().slice("https://pictures.example/".length));
    return route.fulfill({ body: PIXEL, contentType: "image/png" });
  });
  return reached;
}

test("a card that loads the user's data asks for no picture before a press", async ({ page }) => {
  const reached = await pictures(page), card = await openCard(page, [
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
