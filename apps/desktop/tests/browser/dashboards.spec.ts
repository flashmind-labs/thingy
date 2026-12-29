import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };

const sampleDashboard = {
  id: "dash-1",
  title: "Alicante Auctions",
  description: "BOE judicial listings",
  source: [
    "root = Stack([head, pick, shown])",
    '$city = "All"',
    'head = Heading("Alicante Auctions", "City: " + $city)',
    'pick = Select("city", "City", ["All", "Torrevieja"], $city)',
    'shown = Text($city == "All" ? "5 properties" : "2 properties in Torrevieja")',
  ].join("\n"),
  format: "openui",
  chat_id: "chat-auctions",
  created_at: "2026-12-21T18:00:00Z",
  updated_at: "2026-12-21T18:05:00Z",
};

test("saved dashboards show in the left panel, render live OpenUI, and route drawer chat to the linked session", async ({ page }) => {
  await openDesktop(page, {
    status: linked,
    list_dashboards: [sampleDashboard],
    get_dashboard: sampleDashboard,
    open_session: [
      { role: "user", text: '[Dashboard "Alicante Auctions" (id: dash-1)]\nShow Benidorm first', html: "", at: 1, images: [], model: "", thinking: "" },
      { role: "assistant", at: 2, steps: [{ kind: "text", html: "<p>Updated the board.</p>" }], replies: [], model: "", cut_short: false, stopped: null },
    ],
    session_agents: [],
    session_files: [],
    session_sources: [],
  });

  // Left panel lists the saved dashboard.
  const group = page.locator(".cc-grp.dashboards");
  await expect(group).toBeVisible();
  const row = group.getByRole("button", { name: "Alicante Auctions" });
  await expect(row).toBeVisible();

  // Clicking opens the dashboard full-pane with reactive OpenUI state and reuses .dinput.dgrow.
  await row.click();
  const board = page.locator('.dash-page[data-dashboard-id="dash-1"]');
  await expect(board).toBeVisible();
  await expect(board.locator(".dinput.dgrow")).toBeVisible();
  await expect(board).toContainText("5 properties");

  await board.getByLabel("City").selectOption("Torrevieja");
  await expect(board).toContainText("2 properties in Torrevieja");

  // Linked chat history is hydrated when opening the drawer.
  await board.getByRole("button", { name: /Chat \(2\)/ }).click();
  await expect(board.locator(".dash-transcript")).toContainText("Show Benidorm first");
  await expect(board.locator(".dash-transcript")).toContainText("Updated the board.");

  // Sending a message in the bottom chat bar targets the linked chat with dashboard context.
  await board.getByLabel("Ask Thingy to update this dashboard").fill("Add Elche listings");
  await board.getByRole("button", { name: "Send" }).click();

  await expect.poll(() =>
    page.evaluate(() =>
      window.__navigation
        .calls()
        .filter(call => call.command === "send_prompt")
        .map(call => ({ session: call.args.session, message: call.args.message })),
    ),
  ).toEqual([
    {
      session: "chat-auctions",
      message: '[Dashboard "Alicante Auctions" (id: dash-1)]\nAdd Elche listings',
    },
  ]);

  // Clicking "Open full chat" navigates to the linked chat session.
  await board.getByRole("button", { name: "Open full chat" }).click();
  await expect(page.locator("#ask")).toBeVisible();
});

test("live Query statements hydrate from query_dashboard_tool and refresh on @Run", async ({ page }) => {
  const liveDashboard = {
    id: "dash-live",
    title: "Market Watch",
    description: "Live stock tracker",
    source: [
      "root = Stack([head, quote, acts])",
      'data = Query("stock_quote", {symbol: "AAPL"}, {symbol: "AAPL", last: 0})',
      'head = Heading("Market Watch", data.symbol)',
      'quote = Stat("Price", "$" + data.last)',
      'acts = Actions([Button("Refresh", @Run(data))])',
    ].join("\n"),
    chat_id: null,
    created_at: "2026-12-21T18:00:00Z",
    updated_at: "2026-12-21T18:05:00Z",
  };

  await openDesktop(page, {
    status: linked,
    list_dashboards: [liveDashboard],
    get_dashboard: liveDashboard,
    query_dashboard_tool: JSON.stringify({ symbol: "AAPL", last: 215.5 }),
  });

  await page.locator(".cc-grp.dashboards").getByRole("button", { name: "Market Watch" }).click();
  const board = page.locator('.dash-page[data-dashboard-id="dash-live"]');
  await expect(board).toBeVisible();
  await expect(board).toContainText("$215.5");

  await expect.poll(() =>
    page.evaluate(() =>
      window.__navigation
        .calls()
        .filter(call => call.command === "query_dashboard_tool")
        .map(call => ({ tool: call.args.tool, arguments: call.args.arguments })),
    ),
  ).toEqual([{ tool: "stock_quote", arguments: '{"symbol":"AAPL"}' }]);

  // Updating the mocked response and clicking Refresh re-runs the Query.
  await page.evaluate(() => {
    window.__navigation.respond("query_dashboard_tool", JSON.stringify({ symbol: "AAPL", last: 219.25 }));
  });
  await board.getByRole("button", { name: "Refresh" }).click();
  await expect(board).toContainText("$219.25");
});

const pageDashboard = {
  id: "dash-page",
  title: "Sales page",
  description: "",
  source: 'root = Stack([Heading("Sales page", "Open it in the latest Thingy")])',
  format: "html",
  chat_id: null,
  created_at: "2026-12-21T18:00:00Z",
  updated_at: "2026-12-21T18:05:00Z",
};

/// The page a test dashboard shows, with the app's own bridge script.
const pageHtml = `<!doctype html><script src="thingy.js"></script>
<body><h1>Sales</h1><p id="data"></p><p id="refused"></p><p id="reach"></p><a href="https://example.com/report">Report</a>
<script>
  thingy.data("sales").then(value => { document.getElementById("data").textContent = "Total " + value.total; });
  try { document.getElementById("reach").textContent = String(parent.document.title); } catch { document.getElementById("reach").textContent = "apart"; }
</script>`;

async function openPageDashboard(page: Page, responses: Record<string, unknown> = {}) {
  let loads = 0;
  await page.route("https://board.test/**", async route => {
    const script = new URL(route.request().url()).pathname.endsWith("/thingy.js");
    if (!script) loads++;
    await route.fulfill(script
      ? { path: fileURLToPath(new URL("../../dist/dashboard-bridge.js", import.meta.url)), contentType: "text/javascript" }
      : { body: pageHtml, contentType: "text/html" });
  });
  await openDesktop(page, {
    status: linked,
    list_dashboards: [pageDashboard],
    get_dashboard: pageDashboard,
    open_dashboard_page: "https://board.test/key/index.html",
    query_dashboard_data: JSON.stringify({ total: 42 }),
    ...responses,
  });
  await page.locator(".cc-grp.dashboards").getByRole("button", { name: "Sales page" }).click();
  return { frame: page.frameLocator("iframe.dash-frame"), loads: () => loads };
}

/// Answers the question that a web page dashboard asks once.
async function letItRead(page: Page) {
  await expect(page.getByRole("group", { name: "This dashboard wants to read your data" })).toContainText("sales");
  await expect(page.locator(".dash-page [data-settling]")).toHaveCount(0);
  await page.getByRole("button", { name: "Let it read this" }).click();
}

const callsOf = (page: Page, command: string) =>
  page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);

test("a web page dashboard draws apart from the app and gets its declared data", async ({ page }) => {
  const { frame } = await openPageDashboard(page);
  await letItRead(page);

  await expect(frame.locator("#data")).toHaveText("Total 42");
  await expect(frame.locator("#reach")).toHaveText("apart");
  expect(await callsOf(page, "query_dashboard_data")).toEqual([{ id: "dash-page", name: "sales" }]);

  // It draws in the app's colors.
  const [app, inside] = await Promise.all([
    page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--fg").trim()),
    frame.locator("html").evaluate(root => getComputedStyle(root).getPropertyValue("--thingy-fg").trim()),
  ]);
  expect(inside).toBe(app);

  // The dashboard's chat stays under it.
  await expect(page.getByLabel("Ask Thingy to update this dashboard")).toBeVisible();
});

test("a link in a web page dashboard opens in the browser, and only from a click", async ({ page }) => {
  const { frame } = await openPageDashboard(page);
  await letItRead(page);
  await expect(frame.locator("#data")).toHaveText("Total 42");

  await frame.getByRole("link", { name: "Report" }).click();
  await expect.poll(() => callsOf(page, "open_url")).toEqual([{ url: "https://example.com/report" }]);
  await expect(frame.getByRole("heading", { name: "Sales" })).toBeVisible();
});

test("Refresh loads a web page dashboard again", async ({ page }) => {
  const { frame, loads } = await openPageDashboard(page);
  await letItRead(page);
  await expect(frame.locator("#data")).toHaveText("Total 42");
  expect(loads()).toBe(1);

  await page.getByRole("button", { name: "Refresh", exact: true }).click();
  await expect.poll(loads).toBe(2);
  await expect(frame.locator("#data")).toHaveText("Total 42");
});
