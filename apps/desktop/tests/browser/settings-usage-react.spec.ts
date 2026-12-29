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

test("Usage of a server that only has sums is shown without the chart, and the log opens a chat", async ({ page }) => {
  const errors = pageErrors(page);
  const sheet = await openUsage(page, { usage_breakdown: null, agent_metrics: metrics, agent_log: { entries: [line], next: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  const table = sheet.getByRole("table", { name: "Tokens by agent" });

  await expect(table.getByRole("row", { name: /Memory keeper/ })).toContainText("12.3K");
  await expect(sheet.getByText("Update the Thingy server to see tokens over time")).toBeVisible();
  await expect(sheet.getByRole("group", { name: "Tokens an hour" })).toHaveCount(0);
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
  const sheet = await openUsage(page, { usage_breakdown: null, agent_metrics: null, agent_log: null });
  await expect(sheet.getByText("Your Thingy server is too old to report usage.")).toBeVisible();
});

/// A day of use: `total` tokens of `subject`, most of them in the latest hours.
const row = (subject: Record<string, unknown>, total: number, cost = 0) => {
  const weights = Array.from({ length: 24 }, (_, i) => 1 + (i * 7 + total) % 11), sum = weights.reduce((a, b) => a + b);
  return { subject, totals: { calls: 1519, input_tokens: total * 0.9, output_tokens: total * 0.1, cached_tokens: total * 0.45, cost }, tokens: weights.map(weight => total * weight / sum) };
};
const agent = (name: string) => ({ kind: "agent", agent: name, job: null });
const agents = ["chat_turn", "memory_keeper", "profile_curator", "skill_watcher", "sub_agent", "relation_indexer", "embeddings"];
const byAgent = { rows: agents.map((name, i) => row(agent(name), 60_000_000 / 2 ** i, i === 0 ? 0.033 : 0)), agents, models: ["vendor/large", "vendor/small"] };

test("Usage draws tokens over time and opens an agent by model", async ({ page }) => {
  const errors = pageErrors(page);
  const sheet = await openUsage(page, { usage_breakdown: byAgent, agent_log: { entries: [], next: null } });
  const table = sheet.getByRole("table", { name: "Tokens by agent" }), chart = sheet.getByRole("group", { name: "Tokens an hour" });

  await expect(table.getByRole("row", { name: /Chat turns/ })).toContainText("50%");
  await expect(sheet.getByRole("list", { name: "Lines" }).getByRole("listitem")).toHaveText(["Chat turns", "Memory keeper", "Profile curator", "Skill watcher", "Sub-agents", "2 more"]);
  await chart.press("ArrowLeft");
  await expect(chart.getByRole("status")).toContainText("Memory keeper");

  // The tip follows a pointer that moves, once its own script has loaded.
  await expect(async () => {
    await page.mouse.move(5, 5);
    await table.getByRole("button", { name: "Memory keeper" }).hover();
    await expect(page.getByRole("tooltip")).toContainText("saves the facts, preferences, plans and events worth remembering", { timeout: 1000 });
  }).toPass();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/usage-explained.png` });

  await page.evaluate(use => window.__navigation.respond("usage_breakdown", use), { ...byAgent, rows: [row({ kind: "model", model: "vendor/large" }, 1000)] });
  await table.getByRole("button", { name: "Memory keeper" }).click();
  await expect(sheet.getByRole("table", { name: "Tokens by model" }).getByRole("row", { name: /Large/ })).toBeVisible();
  await expect(sheet.getByRole("combobox", { name: "Agent" })).toHaveValue("memory_keeper");
  await expect(sheet.getByRole("radio", { name: "Model" })).toBeChecked();

  const asked = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "usage_breakdown").at(-1)?.args);
  expect(asked).toMatchObject({ by: "model", agent: "memory_keeper", model: null });
  expect(asked?.starts).toHaveLength(24);
  expect(errors).toEqual([]);
});
