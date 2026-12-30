import { readFileSync } from "node:fs";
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
  const csp: string = JSON.parse(readFileSync(new URL("../../../mobile/src-tauri/tauri.conf.json", import.meta.url), "utf8")).app.security.csp;
  let loads = 0;
  await page.route("http://thingyboard.localhost/**", async route => {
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
    open_dashboard_page: "http://thingyboard.localhost/key/index.html",
    query_dashboard_data: JSON.stringify({ total: 42 }),
    ...responses,
  }, "full", csp);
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

test("a link in a web page dashboard opens in the browser, and only from a click", async ({ page }) => {
  const { frame } = await openPageDashboard(page);
  await letItRead(page);
  await expect(frame.locator("#data")).toHaveText("Total 42");

  await frame.getByRole("link", { name: "Report" }).click();
  await expect.poll(() => callsOf(page, "open_url")).toEqual([{ url: "https://example.com/report" }]);
  await expect(frame.getByRole("heading", { name: "Sales" })).toBeVisible();
});
