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
  // The block's tools stand clear of the text before it.
  const lead = await page.getByText("Here is the plan:").boundingBox(), tools = await ready.locator(".oui-tools").boundingBox();
  expect(tools?.y).toBeGreaterThanOrEqual((lead?.y ?? 0) + (lead?.height ?? 0));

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

test("a saved openui reply holds every tab and folded section, each with its title", async ({ page }) => {
  const source = [
    "root = Stack([tabs, more])",
    "tabs = Tabs([one, two])",
    'one = Tab("Lasers", [Table(["System"], [["Beam"]])])',
    'two = Tab("Microwaves", [Table(["System"], [["Pulse"]])])',
    'more = Section("Background", [Text("Folded away")], false)',
  ].join("\n");
  const history = [
    { role: "user", text: "Compare", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", at: 2, steps: [{ kind: "text", html: code(source) }], replies: [], model: "" },
  ];
  await openDesktop(page, { status: linked, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const ready = page.locator('.oui-block[data-openui="ready"]'), save = page.locator('.dreplyacts [data-act="saveReply"]');
  await expect(ready.getByText("Pulse")).toBeHidden();
  await expect(ready.locator(".oui-tab-title").first()).toBeHidden();

  await save.click();
  await page.getByText("Markdown", { exact: true }).click();
  await expect.poll(() => page.evaluate(() => String(window.__navigation.calls().find(call => call.command === "save_text")?.args.text))).toMatch(/Lasers[\s\S]*Beam[\s\S]*Microwaves[\s\S]*Pulse[\s\S]*Folded away/);

  await page.evaluate(() => { window.print = () => Reflect.set(window, "printed", true); });
  await save.click();
  await page.getByText("PDF", { exact: true }).click();
  await expect.poll(() => page.evaluate(() => Reflect.get(window, "printed"))).toBe(true);
  await page.emulateMedia({ media: "print" });
  for (const text of ["Lasers", "Beam", "Microwaves", "Pulse", "Folded away"]) await expect(ready.getByText(text, { exact: true }).filter({ visible: true })).toBeVisible();
  await expect(ready.getByRole("tablist")).toBeHidden();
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
  await expect(ready.getByLabel("Row")).toBeFocused();
  await expect(ready.getByLabel("Row")).toHaveValue("14");
  await expect(page.locator(".oui-block")).toHaveCount(1);

  // The reply still runs, so the answer waits in the queue like a typed prompt.
  await ready.getByRole("button", { name: "Choose" }).click();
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
