import { expect, test } from "@playwright/test";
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
  chat_id: "chat-auctions",
  created_at: "2026-12-21T18:00:00Z",
  updated_at: "2026-12-21T18:05:00Z",
};

test("Dashboards sidebar group stays hidden when empty", async ({ page }) => {
  await openDesktop(page, { status: linked, list_dashboards: [] });
  await expect(page.locator(".cc-grp.dashboards")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Dashboards" })).toHaveCount(0);
});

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
