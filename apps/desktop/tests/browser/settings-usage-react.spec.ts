import { expect, test } from "@playwright/test";
import { openDesktop, openSettings, pageErrors } from "./harness.ts";

const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };

function breakdown(spans: number, until: number | null = null) {
  const chatTokens = Array.from({ length: spans }, (_, i) => (i % 6 === 0 ? 1200 : i % 3 === 0 ? 400 : 0));
  const keeperTokens = Array.from({ length: spans }, (_, i) => (i % 8 === 2 ? 600 : 0));
  const sum = (values: number[]) => values.reduce((total, value) => total + value, 0);
  return {
    rows: [
      {
        subject: { kind: "agent", agent: "chat_turn", job: null },
        totals: { calls: 12, input_tokens: sum(chatTokens) - 1000, output_tokens: 1000, cached_tokens: 500, cost: 0.42 },
        tokens: chatTokens,
      },
      {
        subject: { kind: "agent", agent: "memory_keeper", job: null },
        totals: { calls: 4, input_tokens: sum(keeperTokens) - 200, output_tokens: 200, cached_tokens: 100, cost: 0.08 },
        tokens: keeperTokens,
      },
    ],
    agents: ["chat_turn", "memory_keeper"],
    models: ["anthropic/claude-sonnet-4", "openai/gpt-5.2"],
    until,
  };
}

test("usage requests finer time spans, draws smooth curves, and filters with styled dropdowns", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, {
    settings,
    list_devices: { devices: [], server: "answered" },
    usage_breakdown: breakdown(48),
    agent_log: { entries: [], next: null },
  });

  const sheet = await openSettings(page);
  await sheet.getByRole("button", { name: /^Usage/ }).click();

  // 24 hours uses 48 half-hour spans and renders smooth cubic curves.
  const chart = sheet.getByRole("group", { name: "Tokens every 30 minutes" });
  await expect(chart).toBeVisible();
  const linePath = await chart.locator("path.us-line").first().getAttribute("d");
  expect(linePath).toContain("C");

  const initialCalls = await page.evaluate(() =>
    window.__navigation.calls().filter(call => call.command === "usage_breakdown").map(call => call.args),
  );
  const dayStarts = initialCalls[0]?.starts as number[];
  expect(dayStarts).toHaveLength(48);
  expect(dayStarts[1]! - dayStarts[0]!).toBe(1_800_000);

  // Keyboard navigation reads a 30-minute span in the tooltip.
  await chart.focus();
  await page.keyboard.press("ArrowLeft");
  await expect(chart.getByRole("status")).toBeVisible();
  await expect(chart.getByRole("status")).toContainText(":");

  // 7 days requests hourly spans (<= 400, strictly rising) and updates the chart heading.
  await page.evaluate(value => window.__navigation.respond("usage_breakdown", value), breakdown(168));
  await sheet.getByRole("radiogroup", { name: "Period" }).getByRole("radio", { name: "7 days" }).click();
  await expect(sheet.getByRole("group", { name: "Tokens an hour" })).toBeVisible();

  const weekStarts = await page.evaluate(() =>
    window.__navigation.calls().filter(call => call.command === "usage_breakdown").at(-1)?.args.starts as number[],
  );
  expect(weekStarts.length).toBeGreaterThanOrEqual(144);
  expect(weekStarts.length).toBeLessThanOrEqual(168);
  for (let i = 1; i < weekStarts.length; i++) expect(weekStarts[i]!).toBeGreaterThan(weekStarts[i - 1]!);

  // 30 days requests 3-hour spans (<= 400, strictly rising).
  await page.evaluate(value => window.__navigation.respond("usage_breakdown", value), breakdown(240));
  await sheet.getByRole("radiogroup", { name: "Period" }).getByRole("radio", { name: "30 days" }).click();
  await expect(sheet.getByRole("group", { name: /^Tokens every (3|6) hours$/ })).toBeVisible();

  const monthStarts = await page.evaluate(() =>
    window.__navigation.calls().filter(call => call.command === "usage_breakdown").at(-1)?.args.starts as number[],
  );
  expect(monthStarts.length).toBeGreaterThanOrEqual(232);
  expect(monthStarts.length).toBeLessThanOrEqual(240);
  for (let i = 1; i < monthStarts.length; i++) expect(monthStarts[i]!).toBeGreaterThan(monthStarts[i - 1]!);

  // Custom Agent and Model dropdowns replace native selects, filter cleanly, and Escape keeps Settings open.
  const agentTrigger = sheet.getByRole("button", { name: "Agent: All agents" });
  await expect(agentTrigger).toBeVisible();
  await agentTrigger.click();
  const agentMenu = page.getByRole("menu", { name: "Agent" });
  await expect(agentMenu).toBeVisible();
  await agentMenu.getByRole("menuitemradio", { name: "Memory keeper" }).click();
  await expect(agentMenu).toHaveCount(0);
  await expect(sheet.getByRole("button", { name: "Agent: Memory keeper" })).toHaveAttribute("data-filtered", "true");

  const filteredCall = await page.evaluate(() =>
    window.__navigation.calls().filter(call => call.command === "usage_breakdown").at(-1)?.args,
  );
  expect(filteredCall?.agent).toBe("memory_keeper");

  const modelTrigger = sheet.getByRole("button", { name: "Model: All models" });
  await modelTrigger.click();
  const modelMenu = page.getByRole("menu", { name: "Model" });
  await expect(modelMenu).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(modelMenu).toHaveCount(0);
  await expect(sheet).toBeVisible();

  await modelTrigger.click();
  await page.getByRole("menu", { name: "Model" }).getByRole("menuitemradio", { name: /Claude Sonnet 4/i }).click();
  const modelCall = await page.evaluate(() =>
    window.__navigation.calls().filter(call => call.command === "usage_breakdown").at(-1)?.args,
  );
  expect(modelCall?.model).toBe("anthropic/claude-sonnet-4");

  // A drag across the chart zooms in: the range is asked for, with its end, in finer spans.
  const lastCall = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "usage_breakdown").at(-1)?.args);
  await sheet.getByRole("radiogroup", { name: "Period" }).getByRole("radio", { name: "24 hours" }).click();
  const whole = sheet.getByRole("group", { name: "Tokens every 30 minutes" });
  const starts = (await lastCall())?.starts as number[];
  await whole.scrollIntoViewIfNeeded();
  const box = await whole.boundingBox();
  if (!box) throw new Error("the chart has no box");

  // The points 12 to 16 of the 48: two hours and a half, in two-minute spans.
  const x = (point: number) => box.x + 46 + (box.width - 54) * point / 47;
  await page.evaluate(value => window.__navigation.respond("usage_breakdown", value), breakdown(75, starts[17]!));
  await page.mouse.move(x(12), box.y + 100);
  await page.mouse.down();
  await page.mouse.move(x(16), box.y + 100, { steps: 4 });
  await page.mouse.up();
  await expect(sheet.getByRole("group", { name: "Tokens every 2 minutes" })).toBeVisible();
  const zoomed = await lastCall();
  expect(zoomed?.until).toBe(starts[17]);
  expect((zoomed?.starts as number[])[0]).toBe(starts[12]);
  expect(zoomed?.starts).toHaveLength(75);

  // A double click shows the whole period again.
  await page.evaluate(value => window.__navigation.respond("usage_breakdown", value), breakdown(48));
  await sheet.getByRole("group", { name: "Tokens every 2 minutes" }).dblclick();
  await expect(whole).toBeVisible();
  expect((await lastCall())?.until).toBeNull();

  // Shift with the arrows selects, Enter zooms, and the range button leaves.
  await page.evaluate(value => window.__navigation.respond("usage_breakdown", value), breakdown(30));
  await whole.focus();
  for (const key of ["ArrowLeft", "Shift+ArrowLeft", "Shift+ArrowLeft", "Enter"]) await page.keyboard.press(key);
  await expect(sheet.getByRole("alert")).toHaveText(/Update your Thingy server to zoom in/);
  await page.evaluate(value => window.__navigation.respond("usage_breakdown", value), breakdown(48));
  await sheet.getByTitle("Show the whole period").click();
  await expect(whole).toBeVisible();

  expect(errors).toEqual([]);
});
