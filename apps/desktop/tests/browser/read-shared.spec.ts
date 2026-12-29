import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { decode, encode } from "@msgpack/msgpack";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { captureRun, openDesktop, PHONES, runEvents, servePages } from "./harness.ts";

// In an ordinary chat, a turn can read a chat that another person shared. The server says which
// turns did, and their replies are held as those of a shared chat, on every way they come in.

const linked = { link: "linked", signed_out: false, server: true, live: true, session: null };
const chat = (id: string) => ({ id, title: "My chat", pinned: false, updated_at: 2, archived: false, unread: false, shared_from: null });
const user = (text: string, at: number) => ({ role: "user", text, html: `<p>${text}</p>`, at, images: [], model: "", thinking: "", copied: false });
const reply = (html: string, read_shared: boolean | undefined, more = {}) => ({ role: "assistant", at: null, steps: [{ kind: "text", html }], replies: [], model: "", cut_short: false, stopped: null, copied: false, ...read_shared === undefined ? {} : { read_shared }, ...more });
const CARD = 'root = Stack([price, go])\nprice = Text("Price " + quote.last)\nquote = Query("stock_quote", {symbol: "AAPL"}, {last: 0})\ngo = Button("Next", @OpenUrl("https://pages.example/a"))';
/// A reply with all that can reach out: a picture, a link that hides where it goes, and a card with a query.
const REACHES = `<p>See <a href="https://pages.example/b">the page</a> <img src="https://pictures.example/a.png" alt="Chart"></p><pre><code class="language-openui">${CARD}</code></pre>`;
const APP = { status: linked, list_sessions: [chat("chat-0")], open_session: [user("Before", 1), reply("<p>Earlier</p>", false)], session_agents: [], session_files: [], session_sources: [], alerts_list: [], list_shares: [], list_share_requests: [], list_incoming_shares: [], list_share_people: [], live_chats: [], query_dashboard_tool: JSON.stringify({ last: 7 }) };

const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);
function outside(page: Page): string[] {
  const asked: string[] = [];
  page.on("request", request => { if (/^https?:/.test(request.url()) && new URL(request.url()).hostname !== "app.test") asked.push(request.url()); });
  return asked;
}
async function open(page: Page, responses: Record<string, unknown> = {}) {
  await page.route("https://pictures.example/**", route => route.fulfill({ body: "", contentType: "image/png" }));
  await openDesktop(page, { ...APP, ...responses });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-0" } }));
  await expect(page.locator(".turn").first()).toBeVisible();
}
async function held(page: Page, turn: Locator, asked: string[]) {
  await expect(turn.getByRole("button", { name: "Load picture: pictures.example/a.png, Chart" })).toBeVisible();
  await expect(turn.locator(".dlinkto")).toHaveText("pages.example/b");
  await expect(turn.locator(".oui-asks")).toContainText("This card wants to load data");
  await page.waitForLoadState("networkidle");
  expect(asked).toEqual([]);
}
async function free(turn: Locator, asked: string[]) {
  await expect(turn.locator(".oui-block")).toContainText("Price 7");
  await expect.poll(() => asked).toEqual(["https://pictures.example/a.png"]);
  await expect(turn.locator(".dheldpic, .oui-asks, .dlinkto")).toHaveCount(0);
}
type Send = (event: unknown) => Promise<void>;
const text = (html: string, segment = 0) => ({ kind: "text", segment, html });
const started = { kind: "started", run_id: "run", session_id: "chat-0" };

test("a first prompt's reply is held from the event on, also the text that is there already", async ({ page }) => {
  await open(page);
  const asked = outside(page);
  await captureRun(page);
  await page.locator("#ask").fill("Look it up");
  await page.locator("#ask").press("Enter");
  const send = await runEvents(page), turn = page.locator(".turn").last();
  await send(started);
  await send(text('<p>So far <a href="https://pages.example/c">a link</a></p>'));
  await expect(turn.getByRole("link")).toBeVisible();
  await expect(turn.locator(".dlinkto")).toHaveCount(0);
  await send({ kind: "read_shared" });
  await expect(turn.locator(".dlinkto")).toHaveText("pages.example/c");
  await send(text(REACHES, 1));
  await expect(turn.locator(".dlinkto")).toHaveText(["pages.example/c", "pages.example/b"]);
  await expect(turn.locator(".oui-asks")).toBeVisible();
  await send({ kind: "finished", status: "completed" });
  await expect(turn.getByRole("button", { name: /^Load picture/ })).toBeVisible();
  expect(asked).toEqual([]);
  expect(await calls(page, "query_dashboard_tool")).toEqual([]);

  // Its links open at one press; a card's page is asked for first.
  await turn.getByRole("link", { name: "the page" }).click();
  await expect.poll(() => calls(page, "open_url")).toEqual([{ url: "https://pages.example/b" }]);
  await turn.getByRole("button", { name: "Next" }).click();
  await expect(turn.getByRole("group", { name: "This card wants to open a page" })).toBeVisible();
  expect(await calls(page, "open_url")).toHaveLength(1);

  // The server's copy of the turn can come before it says so.
  await page.evaluate(turns => { window.__navigation.respond("open_session", turns); window.__navigation.emit("sessions-changed", "chat-0"); }, [user("Before", 1), reply("<p>Earlier</p>", false), user("Look it up", 2), reply(`${REACHES}<p>Saved</p>`, false)]);
  await expect(turn).toContainText("Saved");
  await expect(turn.getByRole("button", { name: /^Load picture/ })).toBeVisible();

  // The turn before it did not read one.
  await expect(page.locator(".turn").first().locator(".dlinkto, .oui-asks")).toHaveCount(0);
});

test("a card that is being written when the event comes is held once it is whole", async ({ page }) => {
  await open(page);
  const asked = outside(page);
  await captureRun(page);
  await page.locator("#ask").fill("Look it up");
  await page.locator("#ask").press("Enter");
  const send = await runEvents(page), turn = page.locator(".turn").last(), words = `<p>${"many words ".repeat(300)}</p>`;
  await send(started);
  await send(text(`${words}<pre><code class="language-openui-streaming">${CARD.slice(0, 30)}</code></pre>`));
  await send({ kind: "read_shared" });
  // The words still type out while the rest comes.
  await send(text(`${words}${REACHES}`));
  await held(page, turn, asked);
  expect(await calls(page, "query_dashboard_tool")).toEqual([]);
});

test("text that the user is selecting is held at once", async ({ page }) => {
  await open(page);
  const asked = outside(page);
  await captureRun(page);
  await page.locator("#ask").fill("Look it up");
  await page.locator("#ask").press("Enter");
  const send = await runEvents(page), turn = page.locator(".turn").last();
  await send(started);
  await send(text("<p>Some words</p>"));
  await turn.getByText("Some words").selectText();
  // The rest waits for the selection to leave, but not once it is held.
  await send(text(`<p>Some words</p>${REACHES}`));
  await page.evaluate(() => new Promise(done => { requestAnimationFrame(() => requestAnimationFrame(done)); }));
  await expect(turn.getByRole("link")).toHaveCount(0);
  await send({ kind: "read_shared" });
  await held(page, turn, asked);
  expect(await calls(page, "query_dashboard_tool")).toEqual([]);
});

test("a card that was drawn already loads and opens nothing more by itself", async ({ page }) => {
  await page.clock.install();
  await open(page);
  await captureRun(page);
  await page.locator("#ask").fill("Look it up");
  await page.locator("#ask").press("Enter");
  const send = await runEvents(page), turn = page.locator(".turn").last();
  await send(started);
  await send(text(REACHES.replace("{last: 0})", "{last: 0}, 1)")));
  // It repeats its query by itself until then.
  await expect(turn.locator(".oui-block")).toContainText("Price 7");
  await page.clock.runFor(2_500);
  expect((await calls(page, "query_dashboard_tool")).length).toBeGreaterThan(1);
  await send({ kind: "read_shared" });
  const before = (await calls(page, "query_dashboard_tool")).length;
  await expect(turn.locator(".oui-asks")).toContainText("This card wants to load data");
  await expect(turn.locator(".oui-block")).toContainText("Price 0");
  await expect(turn.locator(".dheldpic")).toBeVisible();
  // The time of two repeats.
  await page.clock.runFor(2_500);
  expect((await calls(page, "query_dashboard_tool")).length).toBe(before);
  // Its buttons ask first from then on too.
  await turn.getByRole("button", { name: "Next" }).click();
  await expect(turn.getByRole("group", { name: "This card wants to open a page" })).toBeVisible();
  expect(await calls(page, "open_url")).toEqual([]);
});

test("a product card's link says where it goes inside the card", async ({ page }) => {
  const card = '<div class="dprods"><div class="dprod"><a class="dprod-card" href="https://shop.example/item?a=b" aria-label="A lamp"><span class="dprod-info"><span class="dprod-store">Shop</span><span class="dprod-title">A lamp</span></span></a></div></div>';
  await open(page, { open_session: [user("One", 1), reply(card, true)] });
  await expect(page.locator(".dprod-info .dlinkto")).toHaveText("shop.example/item?a=b");
  await page.locator(".dprod-card").click();
  await expect.poll(() => calls(page, "open_url")).toEqual([{ url: "https://shop.example/item?a=b" }]);
});

test("Retry holds its new reply", async ({ page }) => {
  await open(page, { open_session: [user("Look it up", 1), reply("<p>Half</p>", false, { stopped: "stopped" })] });
  const asked = outside(page);
  await captureRun(page, "rerun_prompt");
  await page.getByRole("button", { name: "Retry" }).click();
  const send = await runEvents(page);
  for (const event of [started, { kind: "read_shared" }, text(REACHES)]) await send(event);
  await held(page, page.locator(".turn").last(), asked);
});

test("a prompt sent into the run, and the answer to a card, stay held", async ({ page }) => {
  await open(page);
  const asked = outside(page);
  await captureRun(page);
  await page.locator("#ask").fill("Look it up");
  await page.locator("#ask").press("Enter");
  const send = await runEvents(page);
  for (const event of [started, { kind: "read_shared" }, text("<p>One</p>")]) await send(event);
  await page.evaluate(() => { window.__navigation.respond("steer_run", "taken"); window.__navigation.respond("steer_run_with", "taken"); });
  await page.locator("#ask").fill("And this");
  await page.locator("#ask").press("Enter");
  await expect(page.locator(".turn")).toHaveCount(3);
  await send(text(REACHES, 1));
  await held(page, page.locator(".turn").last(), asked);

  await send({ kind: "approval", query_id: "q", app: "Gmail", action: "send email", fields: [], arguments: "" });
  await send({ kind: "finished", status: "waiting" });
  await captureRun(page, "answer_approval");
  await page.locator(".dcard [data-d=allow]").click();
  const resumed = await runEvents(page);
  await resumed({ ...started, run_id: "run-2" });
  await resumed(text(`<p>Then ${REACHES}</p>`, 0));
  await expect(page.locator(".turn").last().getByRole("button", { name: /^Load picture/ }).first()).toBeVisible();
  expect(asked).toEqual([]);
});

test("a run that another device started is held", async ({ page }) => {
  await openDesktop(page, { ...APP, open_session: [user("Before", 1), reply("<p>Earlier</p>", false), user("From my phone", 2)], active_run: { id: "run", scheduled: null } });
  const asked = outside(page);
  await captureRun(page, "follow_run");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-0" } }));
  const send: Send = await runEvents(page);
  for (const event of [started, { kind: "read_shared" }, text(REACHES)]) await send(event);
  await held(page, page.locator(".turn").last(), asked);
});

/// Opens the quick bar on a new chat.
async function openBar(page: Page) {
  await openDesktop(page, { ...APP, open_session: [] });
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#bar")).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("bar-shown", null));
}

test("the quick bar holds its reply", async ({ page }) => {
  await openBar(page);
  const asked = outside(page);
  await captureRun(page);
  await page.locator("#ask").fill("Look it up");
  await page.locator("#ask").press("Enter");
  const send = await runEvents(page);
  for (const event of [{ ...started, session_id: "new" }, { kind: "read_shared" }, text(REACHES), { kind: "finished", status: "completed" }]) await send(event);
  await held(page, page.locator(".turn").last(), asked);
});

test("live mode holds the reply to what was said", async ({ page }) => {
  await openBar(page);
  const asked = outside(page);
  await page.evaluate(view => window.__navigation.emit("live", view), {
    kind: "view", phase: "listening", words: "", partial: "", steady: "", line: null, prev: null, step: null, step_app: null, reply: "", rows: [], progress: null, sounds: false, ready: true,
    speaking: false, pause_sends: true, session: null, title: null, hold_only: false, finishing: false, sheet: false, watching: true, hears: true, problem: null,
  });
  await expect(page.locator("#ldock")).toBeVisible();
  await captureRun(page, "follow_run");
  await page.evaluate(() => window.__navigation.emit("live", { kind: "sent", session: "chat-live", text: "Said aloud", run: "run-live" }));
  const live = await runEvents(page);
  for (const event of [{ ...started, run_id: "run-live", session_id: "chat-live" }, { kind: "read_shared" }, text(REACHES)]) await live(event);
  await held(page, page.locator(".turn").last(), asked);
});

test("a chat opened from history holds the turns that read one, and no others", async ({ page }) => {
  await open(page, { open_session: [user("One", 1), reply(REACHES, true), user("Two", 2), reply("<p>Nothing</p>", false)] });
  const asked = outside(page);
  await held(page, page.locator(".turn").first(), asked);
  // The server found out later: the chat reads the same turn again.
  await page.evaluate(turns => { window.__navigation.respond("open_session", turns); window.__navigation.emit("sessions-changed", "chat-0"); }, [user("One", 1), reply(REACHES, true), user("Two", 2), reply('<p><a href="https://pages.example/d">later</a></p>', true)]);
  await expect(page.locator(".turn").last().locator(".dlinkto")).toHaveText("pages.example/d");
});

test("a turn that was held only until the app knew goes on as others", async ({ page }) => {
  const asked = outside(page);
  await open(page, { open_session: [user("One", 1), reply(REACHES, true)] });
  await held(page, page.locator(".turn").first(), asked);
  await page.evaluate(turns => { window.__navigation.respond("open_session", turns); window.__navigation.emit("sessions-changed", "chat-0"); }, [user("One", 1), reply(REACHES, false)]);
  await free(page.locator(".turn").first(), asked);
});

for (const [what, flag] of [["says no", false], ["is older and says nothing", undefined]] as const) test(`a turn stays as it was when the server ${what}`, async ({ page }) => {
  const asked = outside(page);
  await open(page, { open_session: [user("One", 1), reply(REACHES, flag)] });
  await free(page.locator(".turn").first(), asked);
  // A card in an ordinary chat takes no focus.
  await page.locator(".oui-block .oui-text").click();
  expect(await page.evaluate(() => document.activeElement?.classList.contains("oui-block"))).toBe(false);
  expect(await page.locator(".oui-block").getAttribute("tabindex")).toBeNull();
});

test("the chat beside a dashboard holds pictures and shows where links go", async ({ page }) => {
  const board = { id: "dash", title: "Watch", description: "", source: 'root = Text("Hi")', chat_id: "chat-0", created_at: "2026-12-21T18:00:00Z", updated_at: "2026-12-21T18:05:00Z" };
  await openDesktop(page, { ...APP, list_dashboards: [board], get_dashboard: board, open_session: [user("One", 1), reply(REACHES, true)] });
  const asked = outside(page);
  await captureRun(page);
  await page.locator(".cc-grp.dashboards").getByRole("button", { name: "Watch" }).click();
  const page_ = page.locator(".dash-page");
  await page_.locator("textarea").fill("Change it");
  await page_.locator("textarea").press("Enter");
  const send = await runEvents(page), replies = page_.locator(".dash-reply");
  await expect(replies.first().getByRole("button", { name: /^Load picture/ })).toBeVisible();
  for (const event of [started, text('<p><a href="https://pages.example/c">now</a></p>'), { kind: "read_shared" }, text(REACHES, 1)]) await send(event);
  await expect(replies.last().getByRole("button", { name: /^Load picture/ })).toBeVisible();
  await expect(replies.last().locator(".dlinkto")).toHaveText(["pages.example/c", "pages.example/b"]);
  expect(asked).toEqual([]);
  await replies.first().getByRole("button", { name: /^Load picture/ }).click();
  await expect.poll(() => asked).toEqual(["https://pictures.example/a.png"]);
});

test("a window that opens on a dashboard holds the replies of its shared chat before the list names it", async ({ page }) => {
  const board = { id: "dash", title: "Watch", description: "", source: 'root = Text("Hi")', chat_id: "chat-0", created_at: "2026-12-21T18:00:00Z", updated_at: "2026-12-21T18:05:00Z" };
  const theirs = [{ ...user("Theirs", 1), copied: true }, reply("<p>Theirs</p>", false, { copied: true })];
  await openDesktop(page, { ...APP, list_dashboards: [board], get_dashboard: board, open_session: [...theirs, user("One", 3), reply(REACHES, false)] });
  const asked = outside(page);
  await page.evaluate(() => window.__navigation.open({ dashboard: { id: "dash" } }));
  await page.getByRole("button", { name: "Chat (4)" }).click();
  const last = page.locator(".dash-page .dash-reply").last();
  await expect(last.getByRole("button", { name: /^Load picture/ })).toBeVisible();
  await expect(last.locator(".dlinkto")).toHaveText("pages.example/b");
  await page.waitForLoadState("networkidle");
  expect(asked).toEqual([]);
});

test.describe("on a phone", () => {
  test.use(PHONES["a phone"]);
  test("a held reply takes a finger", async ({ page }) => {
    await open(page, { open_session: [user("One", 1), reply(REACHES, true)] });
    const asked = outside(page), turn = page.locator(".turn").first();
    await held(page, turn, asked);
    await turn.locator(".oui-asks").getByRole("button", { name: /^Load from/ }).scrollIntoViewIfNeeded();
    await expect(turn.locator("[data-settling]")).toHaveCount(0);
    await turn.getByRole("button", { name: "Load from Yahoo Finance (the price of AAPL)" }).tap();
    await expect(turn.locator(".oui-block")).toContainText("Price 7");
  });
});

// ---------- Where links go ----------

const LONG = `${"part.".repeat(16)}pages.example`, PATH = `/${"a".repeat(80)}`;
for (const [what, href, said, shown] of [
  ["a user name before the host", "https://first.example@pages.example/a", "https://first.example@pages.example/a", "pages.example/a"],
  ["a host in other letters", "https://p\u0430ges.example/a", "https://p\u0430ges.example/a", "xn--pges-53d.example/a"],
  ["a long host", `https://${LONG}/a`, "the page", `${LONG}/a`],
  ["a long path, said as it is cut", `https://pages.example${PATH}`, `pages.example${PATH.slice(0, 60)}\u2026`, `pages.example${PATH.slice(0, 60)}\u2026`],
  ["a mail host in other letters", "mailto:ana@p\u0430ges.example", "ana@pages.example", "ana@xn--pges-53d.example"],
] as const) test(`a link with ${what} shows its real address`, async ({ page }) => {
  const link = `<p><a href="${href}">${said}</a></p>`, pictured = href.startsWith("https") ? `<p><img src="${href}" alt="Chart"></p>` : "";
  await open(page, { open_session: [{ ...user("One", 1), html: link, copied: true }, reply(link + pictured, false, { copied: true }), user("Two", 2), reply(link + pictured, true)] });
  // Another person's links to a mail address are only their text.
  const places = page.locator(".dlinkto"), all = href.startsWith("mailto") ? [shown] : [shown, shown, shown];
  await expect(places).toHaveText(all);
  if (pictured) await expect(page.locator(".dheldpic b")).toHaveText([shown, shown]);
});

test("a link that says all of its address shows it once", async ({ page }) => {
  await open(page, { open_session: [user("One", 1), reply('<p><a href="https://pages.example/a">https://pages.example/a</a> <a href="https://pages.example/b">pages.example/b</a></p>', true)] });
  await expect(page.locator(".turn").getByRole("link")).toHaveCount(2);
  await expect(page.locator(".dlinkto")).toHaveCount(0);
});

// ---------- What tools send ----------

const csp: string = JSON.parse(readFileSync(new URL("../../src-tauri/tauri.conf.json", import.meta.url), "utf8")).app.security.csp;
const base64 = (text: string) => Buffer.from(text).toString("base64");
const sending = (more: Record<string, unknown>) => ({ kind: "tool", name: "send_file", label: "Sending", success: true, route: null, shown: null, file: null, images: [], products: null, cards: null, chart: null, agent: null, output: "", arguments: null, ...more });
const file = (name: string, mime: string, id = name) => ({ id, name, mime, size: 900 });
const sent = (steps: unknown[], read_shared: boolean) => ({ ...reply("", read_shared), steps: [...steps, { kind: "text", html: "<p>Here</p>" }] });
const panel = (page: Page) => page.locator("#side-panel");
const card = (page: Page, name: string) => page.locator(".dfile", { hasText: name });
const PRODUCT = { title: "A lamp", url: "https://shop.example/item", store: "Shop", image: "https://pictures.example/lamp.png", price: "20 EUR", was: null, meta: null, label: "A lamp" };
const RECOMMENDED = '<div class="drecs"><a class="drec" href="https://shop.example/film" aria-label="A film"><span class="drec-img"><img src="https://pictures.example/film.png" alt=""></span><span class="drec-info"><span class="drec-title">A film</span></span></a></div>';
async function openFiles(page: Page, session: unknown[], responses: Record<string, unknown> = {}) {
  await openDesktop(page, { ...APP, open_file: null, open_file_page: null, list_apps: [], ...responses, open_session: session }, "full", csp);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-0" } }));
  await expect(page.locator(".turn").first()).toBeVisible();
}

test("pictures and cards that a tool sends wait for a press", async ({ page }) => {
  const asked = outside(page), steps = [sending({ images: [{ url: "https://pictures.example/one.png", caption: "One" }, { url: "https://pictures.example/two.png", caption: "Two" }] }), sending({ products: [PRODUCT] }), sending({ cards: RECOMMENDED })];
  await open(page, { open_session: [user("One", 1), sent(steps, true)] });
  await page.route("https://pictures.example/**", route => route.fulfill({ body: Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==", "base64"), contentType: "image/png" }));
  await expect(page.getByRole("button", { name: /^Load picture/ })).toHaveCount(3);
  await expect(page.locator(".dlinkto")).toHaveText(["shop.example/item", "shop.example/film"]);
  await page.waitForLoadState("networkidle");
  expect(asked).toEqual([]);

  // A press loads that one, and the viewer goes on to no other.
  await page.getByRole("button", { name: "Load picture: pictures.example/one.png, One" }).click();
  await expect.poll(() => asked).toEqual(["https://pictures.example/one.png"]);
  await page.getByRole("button", { name: "One", exact: true }).click();
  await expect(panel(page)).toContainText("One");
  await expect(panel(page).getByRole("button", { name: "Next" })).toHaveCount(0);
  await page.getByRole("button", { name: "Load picture: pictures.example/lamp.png, A lamp" }).click();
  await expect.poll(() => new Set(asked)).toEqual(new Set(["https://pictures.example/one.png", "https://pictures.example/lamp.png"]));
});

test("a Markdown file is drawn as other held text", async ({ page }) => {
  const asked = outside(page);
  await openFiles(page, [user("One", 1), sent([sending({ file: file("notes.md", "text/markdown") })], true)], { file_data: base64("# Notes"), document_html: REACHES });
  await card(page, "notes.md").click();
  await expect(panel(page).locator(".dlinkto")).toHaveText("pages.example/b");
  await expect(panel(page).getByRole("button", { name: /^Load picture/ })).toBeVisible();
  await expect(panel(page).getByRole("button", { name: "Open in another app" })).toHaveCount(0);
  await page.waitForLoadState("networkidle");
  expect(asked).toEqual([]);
  await panel(page).getByRole("button", { name: /^Load picture/ }).click();
  await expect.poll(() => asked).toEqual(["https://pictures.example/a.png"]);
});

for (const held of [true, false]) test(`a page that Thingy just wrote ${held ? "waits for a press after the event" : "opens by itself in another turn"}`, async ({ page }) => {
  await openFiles(page, [user("Before", 1), reply("<p>Earlier</p>", false)], { file_data: base64("<h1>Report</h1>") });
  await captureRun(page);
  await page.locator("#ask").fill("Write it");
  await page.locator("#ask").press("Enter");
  const send = await runEvents(page);
  await send(started);
  if (held) await send({ kind: "read_shared" });
  await send({ ...sending({ file: { ...file("report.html", "text/html"), opens: true } }), kind: "tool_result", call_id: "c", parent: null });
  await expect(card(page, "report.html")).toBeVisible();
  await expect(panel(page)).toHaveCount(held ? 0 : 1);
});

test("a held file stays held in another chat, after a restart too", async ({ page }) => {
  await openFiles(page, [user("One", 1), sent([sending({ file: file("report.html", "text/html", "f1") })], true)], { file_data: base64("<h1>Report</h1>"), shown_card: { emails: [], files: [file("report.html", "text/html", "f1"), file("other.html", "text/html", "f2")] } });
  await expect(card(page, "report.html")).toBeVisible();
  await page.reload();
  await page.waitForFunction(() => window.__navigation.ready());
  await page.evaluate(turns => { window.__navigation.respond("open_session", turns); window.__navigation.open({ chat: { session: "chat-1" } }); }, [user("Two", 2), sent([sending({ name: "show", shown: "call-1" })], false)]);
  await card(page, "report.html").click();
  await expect(panel(page)).toContainText("This page has no internet");
  await card(page, "other.html").click();
  await expect(panel(page)).toContainText("other.html");
  await expect(panel(page)).not.toContainText("This page has no internet");
});

for (const [name, mime] of [["report.xhtml", "application/xhtml+xml"], ["drawing.svg", "image/svg+xml"]]) test(`${name}, which a browser would run, opens held and in no other app`, async ({ page }) => {
  await openFiles(page, [user("One", 1), sent([sending({ file: file(name, mime) })], true)], { file_data: base64('<svg xmlns="http://www.w3.org/2000/svg"><text y="15">Drawn</text></svg>') });
  await card(page, name).click();
  await expect(panel(page)).toContainText("This page has no internet");
  await expect(panel(page).locator("iframe").contentFrame().getByText("Drawn")).toBeVisible();
  expect(await calls(page, "open_file")).toEqual([]);
});

test("the quick bar has no panel, so a held file opens nowhere there", async ({ page }) => {
  await openDesktop(page, { ...APP, open_file: null, open_session: [user("One", 1), sent([sending({ file: file("report.html", "text/html") }), sending({ file: file("letter.docx", "application/msword") })], true)], status: { ...linked, session: "chat-0" } });
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#bar")).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("bar-shown", "open"));
  await card(page, "report.html").click();
  await expect(card(page, "report.html")).toContainText("Open this chat in the window to see it.");
  await card(page, "letter.docx").click();
  await expect(card(page, "letter.docx")).toContainText("Thingy does not open it in another app");
  expect(await calls(page, "open_file")).toEqual([]);
});

// ---------- The web app ----------

const ID = "01234567-89ab-cdef-0123-456789abcdef", MARKDOWN = "See [the page](https://pages.example/b) ![Chart](https://pictures.example/a.png)\n\n```openui\n" + CARD + "\n```";
interface Asked { op: string; id: number; body: Record<string, unknown> }
async function openWeb(page: Page, answers: Record<string, unknown>) {
  const asked: Asked[] = [];
  let say: (message: unknown) => void = () => {};
  await servePages(page);
  await page.route("https://app.test/v1/server", route => route.fulfill({ body: Buffer.from(encode({ id: "ab".repeat(32), login: false })), contentType: "application/msgpack" }));
  await page.route("https://app.test/v1/session", route => route.fulfill({ body: Buffer.from(encode({ token: "t", expires_in: 3600 })), contentType: "application/msgpack" }));
  await page.routeWebSocket("wss://app.test/v1/ws", socket => {
    say = message => socket.send(Buffer.from(encode(message)));
    socket.onMessage(raw => {
      if (typeof raw === "string") return;
      const frame = decode(new Uint8Array(raw)) as { type: string; id: number; op: string; body: Uint8Array };
      if (frame.type === "auth") return say({ type: "authed", server: "s", key: "k", guest: false });
      if (frame.type !== "request") return;
      const body = decode(frame.body) as Record<string, unknown>;
      asked.push({ op: frame.op, id: frame.id, body });
      if (frame.op === "Chat" || frame.op === "GetEvents") return;
      const found = frame.op in answers ? answers[frame.op] : new Error(`${frame.op} is not a request`);
      const answer: unknown = typeof found === "function" ? found(body) : found;
      say(answer instanceof Error ? { type: "error", id: frame.id, status: 400, refused: null, error: [0, answer.message] } : { type: "reply", id: frame.id, body: encode(answer) });
    });
  });
  await page.goto("https://app.test/web.html");
  await page.locator("#side").getByRole("button", { name: "My chat", exact: true }).click();
  await expect(page.locator(".turn").first()).toBeVisible();
  return { asked, event: (op: string, event: unknown) => { const call = asked.findLast(each => each.op === op); say({ type: "frame", id: call?.id, body: encode({ seq: 1, event }) }); } };
}
const entries = (at: number, said: string) => [[0, "Asked", at, null], [1, said, at + 1, [], null, "", ""]];
const synced = (id: number, at: number, said: string, read_shared?: boolean) => ({ revision: { id, update_id: 1, count: 2 }, copied: false, entries: entries(at, said), ...read_shared === undefined ? {} : { read_shared } });
const WEB = { ListSessions: [{ ...chat(ID), id: ID }], ListActiveRuns: [], ActiveRun: null, GetSession: [...entries(1, "Earlier"), ...entries(3, MARKDOWN)] };

test("the web app holds the reply to a prompt", async ({ page }) => {
  const outer = outside(page), bytes = Uint8Array.from(Buffer.from(ID.replaceAll("-", ""), "hex"));
  const web = await openWeb(page, { ...WEB, GetSession: entries(1, "Earlier") });
  await page.locator("#ask").fill("Look it up");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => web.asked.find(call => call.op === "Chat")?.body).toMatchObject({ session_id: bytes, read_shared: true, message: "Look it up" });
  for (const event of [[7, "run", ID], [16], [0, MARKDOWN]]) web.event("Chat", event);
  await held(page, page.locator(".turn").last(), outer);
});

test("the web app holds a run that another device started", async ({ page }) => {
  const outer = outside(page), web = await openWeb(page, { ...WEB, GetSession: entries(1, "Earlier"), ActiveRun: { id: "run", session_id: ID, status: "running" } });
  await expect.poll(() => web.asked.find(call => call.op === "GetEvents")?.body).toMatchObject({ run_id: "run", after: 0, read_shared: true });
  for (const event of [[7, "run", ID], [16], [0, MARKDOWN]]) web.event("GetEvents", event);
  await held(page, page.locator(".turn").last(), outer);
});

const page_ = (turns: unknown[], more = false) => ({ turns, more });
for (const [what, sync, isHeld] of [
  ["says that a turn read one", page_([synced(1, 1, "Earlier", false), synced(2, 3, MARKDOWN, true)]), true],
  ["does not know the newest one yet", page_([synced(1, 1, "Earlier", false)]), true],
  ["cannot be asked just now", new Error("Server error"), true],
  ["says that no turn did", page_([synced(1, 1, "Earlier", false), synced(2, 3, MARKDOWN, false)]), false],
  ["is older and says nothing", page_([synced(1, 1, "Earlier"), synced(2, 3, MARKDOWN)]), false],
  ["does not know the question", new Error("SyncSession is not a request"), false],
] as const) test(`the web app ${isHeld ? "holds" : "leaves"} a chat's replies when the server ${what}`, async ({ page }) => {
  await page.route("https://pictures.example/**", route => route.fulfill({ body: "", contentType: "image/png" }));
  const outer = outside(page), web = await openWeb(page, { ...WEB, SyncSession: sync, QueryDashboardTool: JSON.stringify({ last: 7 }) });
  const turn = page.locator(".turn").last();
  if (isHeld) await held(page, turn, outer); else await free(turn, outer);
  expect(web.asked.filter(call => call.op === "SyncSession")).toHaveLength(1);
});

test("the web app reads a long chat back only to an answered turn with no mark", async ({ page }) => {
  const history = [...entries(1, MARKDOWN), ...entries(3, MARKDOWN), ...entries(5, MARKDOWN)];
  const web = await openWeb(page, { ...WEB, GetSession: history, SyncSession: page_([synced(2, 3, MARKDOWN, false), synced(3, 5, MARKDOWN, true)], true) });
  await expect(page.locator(".turn")).toHaveCount(3);
  await expect(page.locator(".turn").last().locator(".dheldpic")).toBeVisible();
  await expect(page.locator(".dheldpic")).toHaveCount(1);
  expect(web.asked.filter(call => call.op === "SyncSession")).toHaveLength(1);
});

test("the web app reads further back while every turn has a mark, and holds a reply it was not told of", async ({ page }) => {
  const history = [...entries(1, MARKDOWN), ...entries(3, MARKDOWN), ...entries(5, MARKDOWN), ...entries(7, MARKDOWN)];
  const pages = (body: Record<string, unknown>) => body.before === null ? page_([synced(3, 5, MARKDOWN, true)], true) : page_([synced(1, 1, MARKDOWN, false), synced(2, 3, MARKDOWN, true)]);
  const web = await openWeb(page, { ...WEB, GetSession: history, SyncSession: pages });
  await expect(page.locator(".turn")).toHaveCount(4);
  await expect(page.locator(".turn").last().locator(".dheldpic")).toBeVisible();
  await expect(page.locator(".dheldpic")).toHaveCount(3);
  await expect(page.locator(".turn").first().locator(".dheldpic")).toHaveCount(0);
  expect(web.asked.filter(call => call.op === "SyncSession").map(call => call.body.before)).toEqual([null, 3]);
});

test("the web app sends each decision and prompt as the server reads it", async ({ page }) => {
  // The numbers of the server's own type, and the bytes it froze.
  const source = readFileSync(new URL("../../../../crates/proto/src/chat.rs", import.meta.url), "utf8").split("pub enum ApprovalDecision {")[1].split("\n    }")[0];
  const numbers = Object.fromEntries([...source.matchAll(/(\d+) (\w+) \{\}/g)].map(([, number, name]) => [name, Number(number)]));
  const fixture = decode(readFileSync(new URL("../../../../crates/proto/tests/wire/named/040-AnswerApproval.request", import.meta.url))) as { decision: unknown }[];
  expect(fixture.map(each => each.decision)).toEqual([[numbers.Deny], [numbers.Allow], [numbers.Always]]);

  // The page asks through the same backend, bundled with its own connection.
  const { outputFiles } = await build({ stdin: { contents: 'export { webInvoke } from "./src/web/backend.ts";', resolveDir: fileURLToPath(new URL("../..", import.meta.url)) }, bundle: true, format: "iife", globalName: "backend", write: false, jsx: "automatic", loader: { ".svg": "text" } });
  const web = await openWeb(page, { ...WEB, AnswerApproval: { id: "run", session_id: ID, status: "running" } });
  await page.addScriptTag({ content: outputFiles[0].text });
  const invoke = (command: string, args: Record<string, unknown>) => page.evaluate(([name, given]) => { void Reflect.get(window, "backend").webInvoke(name, given); }, [command, args] as const);
  const last = (op: string) => web.asked.filter(call => call.op === op).at(-1)?.body;

  for (const [said, number, for_session] of [["deny", numbers.Deny, false], ["allow", numbers.Allow, false], ["session", numbers.Allow, true], ["always", numbers.Always, false], ["something else", numbers.Deny, false]] as const) {
    await invoke("answer_approval", { session: ID, queryId: said, decision: said });
    await expect.poll(() => last("AnswerApproval")).toMatchObject({ query_id: said, decision: [number], for_session });
    expect(last("AnswerApproval")?.session_id).toHaveLength(16);
  }

  // A prompt's level goes by name, and its files as their bytes.
  await invoke("send_prompt", { session: ID, message: "Read it", images: [], files: [{ name: "a.txt", mime: "text/plain", data: base64("abc") }], thinking: "low", model: null });
  await expect.poll(() => last("Chat")).toMatchObject({ thinking_pick: "low", files: [{ name: "a.txt", mime: "text/plain", data: Uint8Array.from(Buffer.from("abc")) }] });
});
