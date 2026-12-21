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
    open_session: [],
    session_agents: [],
    session_files: [],
    session_sources: [],
  });

  // Left panel lists the saved dashboard.
  const group = page.locator(".cc-grp.dashboards");
  await expect(group).toBeVisible();
  const row = group.getByRole("button", { name: "Alicante Auctions" });
  await expect(row).toBeVisible();

  // Clicking opens the dashboard full-pane with reactive OpenUI state.
  await row.click();
  const board = page.locator('.dash-page[data-dashboard-id="dash-1"]');
  await expect(board).toBeVisible();
  await expect(board).toContainText("5 properties");

  await board.getByLabel("City").selectOption("Torrevieja");
  await expect(board).toContainText("2 properties in Torrevieja");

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
