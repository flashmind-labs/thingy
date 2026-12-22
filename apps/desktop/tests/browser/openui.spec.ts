import { expect, test, type Page } from "@playwright/test";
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

async function openReply(page: Page, source: string) {
  const history = [
    { role: "user", text: "Show me", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html: `<p>Here:</p>${code(source)}` }], replies: [], model: "" },
  ];
  await openDesktop(page, { status: linked, open_session: history, session_agents: [], session_files: [], session_sources: [] });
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
