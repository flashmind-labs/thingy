import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { decode, encode } from "@msgpack/msgpack";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { captureRun, openDesktop, runEvents, servePages } from "./harness.ts";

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

test("a chat opened from history holds the turns that read one, and no others", async ({ page }) => {
  await open(page, { open_session: [user("One", 1), reply(REACHES, true), user("Two", 2), reply("<p>Nothing</p>", false)] });
  const asked = outside(page);
  await held(page, page.locator(".turn").first(), asked);
  // The server found out later: the chat reads the same turn again.
  await page.evaluate(turns => { window.__navigation.respond("open_session", turns); window.__navigation.emit("sessions-changed", "chat-0"); }, [user("One", 1), reply(REACHES, true), user("Two", 2), reply('<p><a href="https://pages.example/d">later</a></p>', true)]);
  await expect(page.locator(".turn").last().locator(".dlinkto")).toHaveText("pages.example/d");
});


// ---------- Where links go ----------

test("sent links show the source title or a readable path and keep the destination", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  const url = "https://example.com/blog/one-week-with-tools?view=full#details";
  const icon = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><circle cx="8" cy="8" r="8"/></svg>')}`;
  const message = { ...user(url, 1), html: `<p>read this<br><a href="${url}">${url}</a><br>could it be useful for me?</p>` };
  await open(page, { find_site_icon: icon, open_session: [message, reply('<p><a href="https://example.test/guide">Guide</a></p>', false), { ...message, at: 2, html: message.html.replaceAll("example.com", "example.org") }],
    session_sources: [{ message: 1, sources: [{ url, title: "One week with Tools" }] }] });

  const links = page.locator(".said a");
  await expect(links).toHaveText(["One week with Tools", "One week with tools"]);
  await expect(links.first()).toHaveAttribute("href", url);
  await expect(links.first()).toHaveAttribute("title", url);
  await expect(links.first().locator(".dlink-icon")).toHaveAttribute("data-initial", "E");
  await expect(links.last().locator("img")).toHaveJSProperty("naturalWidth", 16);

  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await links.first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "Copy link address" }).click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe(url);
  await page.getByRole("link", { name: "Guide" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Copy link address" }).click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe("https://example.test/guide");
});

test("a reply's link shows the server's copy of its site's icon, and the app asks no site", async ({ page }) => {
  const icon = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><circle cx="12" cy="12" r="12"/></svg>')}`;
  const asked = outside(page);
  const link = (href: string) => `<a href="${href}">${href}</a>`;
  await open(page, { open_session: [user("check", 1), reply(`<p>${link("https://secret.example.com/docs")} ${link("https://example.org/b")}</p>`, false)], find_site_icon: icon });

  const images = page.locator(".dcoderen.agent .dlink-icon img");
  await expect(images).toHaveCount(2);
  await expect(images.first()).toHaveJSProperty("naturalWidth", 24);
  expect(await images.first().boundingBox()).toMatchObject({ width: 16, height: 16 });
  const sites = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "find_site_icon").map(call => call.args));
  expect(sites).toEqual([{ site: "https://example.com" }, { site: "https://example.org" }]);
  expect(asked).toEqual([]);
});

test("a signed webhook post shows its link's icon, an unsigned one asks for none", async ({ page }) => {
  const icon = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><circle cx="8" cy="8" r="8"/></svg>')}`;
  const link = (href: string) => `<p><a href="${href}">${href}</a></p>`;
  await open(page, { open_session: [user("One", 1), reply(link("https://example.org/a"), false, { posted: true, copied: true }), user("Two", 2), reply(link("https://example.com/b"), false, { posted: true })], find_site_icon: icon });

  await expect(page.locator(".turn.posted .dlink-icon img")).toHaveCount(1);
  expect(await calls(page, "find_site_icon")).toEqual([{ site: "https://example.com" }]);
});

test("a link keeps its letter when the server answers an address, not a copy", async ({ page }) => {
  const asked = outside(page);
  await open(page, { open_session: [user("check", 1), reply('<p><a href="https://example.com/docs">https://example.com/docs</a></p>', false)], find_site_icon: "https://example.com/icon.png" });

  await expect.poll(() => calls(page, "find_site_icon")).toHaveLength(1);
  await expect(page.locator(".dcoderen.agent .dlink-icon")).toHaveAttribute("data-initial", "E");
  await expect(page.locator(".dcoderen.agent .dlink-icon img")).toHaveCount(0);
  expect(asked).toEqual([]);
});

test("a link with a host in other letters shows its real address", async ({ page }) => {
  const href = "https://p\u0430ges.example/a", shown = "xn--pges-53d.example/a", link = `<p><a href="${href}">${href}</a></p>`, pictured = `${link}<p><img src="${href}" alt="Chart"></p>`;
  await open(page, { open_session: [{ ...user("One", 1), html: link, copied: true }, reply(pictured, false, { copied: true }), user("Two", 2), reply(pictured, true)] });
  await expect(page.locator(".dlinkto")).toHaveText([shown, shown, shown]);
  await expect(page.locator(".said .dlink-icon")).toHaveCount(0);
  await expect(page.locator(".dheldpic b")).toHaveText([shown, shown]);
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
  await expect.poll(() => web.asked.find(call => call.op === "Chat")?.body).toMatchObject({ session_id: bytes, read_shared: true, tool_arguments: true, message: "Look it up" });
  for (const event of [[7, "run", ID], [16], [0, MARKDOWN]]) web.event("Chat", event);
  await held(page, page.locator(".turn").last(), outer);
});

const page_ = (turns: unknown[], more = false) => ({ turns, more });
test("the web app holds a chat's replies when the server says that a turn read one", async ({ page }) => {
  const sync = page_([synced(1, 1, "Earlier", false), synced(2, 3, MARKDOWN, true)]);
  await page.route("https://pictures.example/**", route => route.fulfill({ body: "", contentType: "image/png" }));
  const outer = outside(page), web = await openWeb(page, { ...WEB, SyncSession: sync, QueryDashboardTool: JSON.stringify({ last: 7 }) });
  const turn = page.locator(".turn").last();
  await held(page, turn, outer);
  expect(web.asked.filter(call => call.op === "SyncSession")).toHaveLength(1);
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
  await invoke("send_prompt", { session: ID, message: "Think", images: [], files: [], thinking: "xhigh", model: null });
  await expect.poll(() => last("Chat")).toMatchObject({ message: "Think", thinking_pick: "xhigh" });

  // A chat's picks and draft go by its id's bytes.
  await invoke("set_chat_pick", { id: ID, pick: { model: "vendor/other", thinking: "xhigh" } });
  await expect.poll(() => last("SetChatPick")).toMatchObject({ pick: { model: "vendor/other", thinking: "xhigh" } });
  expect(last("SetChatPick")?.chat).toHaveLength(16);
  await invoke("chat_pick", { id: ID });
  await expect.poll(() => last("GetChatPick")?.chat).toHaveLength(16);

  await invoke("set_chat_draft", { id: ID, draft: "unsent words" });
  await expect.poll(() => last("SetChatDraft")).toMatchObject({ draft: "unsent words" });
  expect(last("SetChatDraft")?.chat).toHaveLength(16);
  await invoke("chat_draft", { id: ID });
  await expect.poll(() => last("GetChatDraft")?.chat).toHaveLength(16);
});
