import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const base = { settings, list_devices: { devices: [], server: "answered" }, list_apps: [], list_mcp_servers: [] };
const totals = { calls: 2, input_tokens: 12300, output_tokens: 450, cached_tokens: 9000, cost: 0.42 };
const metrics = { day: [{ agent: "memory_keeper", job: null, totals }], week: [{ agent: null, job: "helpers", totals }], month: [] };
const line = { id: 2, at_ms: Date.now(), agent: "memory_keeper", action: "memory_added", chat_id: "11111111-1111-1111-1111-111111111111", chat_title: "Trip plans", chat_deleted: false, detail: "Likes window seats." };

async function openUsage(page: import("@playwright/test").Page, responses: Record<string, unknown>) {
  await openDesktop(page, { ...base, ...responses });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("navigation", { name: "Settings pages" }).getByRole("button", { name: "Usage" }).click();
  return sheet;
}

test("Usage shows tokens per agent and opens a chat from the log", async ({ page }) => {
  const errors = pageErrors(page);
  const sheet = await openUsage(page, { agent_metrics: metrics, agent_log: { entries: [line], next: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  const table = sheet.getByRole("table", { name: "Tokens by agent" });

  await expect(table.getByRole("row", { name: /Memory keeper/ })).toContainText("12.3K");
  await sheet.getByRole("radio", { name: "7 days" }).click();
  await expect(table.getByRole("row", { name: /Earlier: Helpers/ })).toBeVisible();
  await sheet.getByRole("radio", { name: "30 days" }).click();
  await expect(sheet.getByText("No model calls in this period.")).toBeVisible();

  const activity = sheet.getByRole("list", { name: "Activity" });
  await expect(activity).toContainText("Memory keeper added a memory after chat Trip plans");
  await expect(activity).toContainText("Likes window seats.");
  await activity.getByRole("button", { name: "Trip plans" }).click();
  await expect(sheet).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "open_session" && call.args.id === "11111111-1111-1111-1111-111111111111"))).toBe(true);
  expect(errors).toEqual([]);
});

test("Usage says an older server cannot report", async ({ page }) => {
  const sheet = await openUsage(page, { agent_metrics: null, agent_log: null });
  await expect(sheet.getByText("Your Thingy server is too old to report usage.")).toBeVisible();
});
