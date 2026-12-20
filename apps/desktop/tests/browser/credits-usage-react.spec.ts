import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const credits = { remaining: 13.4, used: 86.6, total: 100 };
const totals = { calls: 4, input_tokens: 45_210, output_tokens: 1_830, cached_tokens: 38_000, cache_write_tokens: 0, reasoning_tokens: 640, cost: 0.0421 };
const usage_details = {
  account: { today: 0.42, week: 3.1, month: 12.25, total: 86.6 },
  chat: totals,
  background: { ...totals, calls: 1, input_tokens: 4000, output_tokens: 300, reasoning_tokens: null, cost: 0.004 },
  last_reply: { ...totals, calls: 2, input_tokens: 12_300, cached_tokens: 9_800, output_tokens: 410, reasoning_tokens: null, cost: 0.011 },
  served_by: ["Parasail"],
  background_served_by: ["DeepInfra"],
  served_last_day: [
    { model: "vendor/chat-model", hosts: [{ provider: "Parasail", calls: 30 }, { provider: "DeepInfra", calls: 4 }], calls: 34, last: "Parasail" },
    { model: "google/gemini-embedding-2", hosts: [{ provider: "Google", calls: 12 }], calls: 12, last: "Google" },
  ],
};
const shot = process.env.USAGE_SCREEN;

test("the credits popover shows the account's, the chat's and the last reply's usage, and opens OpenRouter", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { credits, usage_details });
  await page.getByRole("button", { name: "OpenRouter credits: $13.40 left" }).click();
  const pop = page.getByRole("dialog", { name: "OpenRouter credits" });

  const account = pop.getByRole("region", { name: "Account" });
  await expect(account.getByRole("row")).toHaveText(["Today$0.42", "This week$3.10", "This month$12.25", "Total spent$86.60"]);
  const chat = pop.getByRole("region", { name: "This chat" });
  await expect(chat.getByRole("row")).toHaveText(["Cost4 calls$0.042", "Input38k cached45.2k", "Output640 reasoning1.8k", "Background1 call, 4.3k tokens$0.004", "Background served byDeepInfra"]);
  const last = pop.getByRole("region", { name: "Last reply" });
  await expect(last.getByRole("row").first()).toHaveText("Cost2 calls$0.011");
  await expect(last.getByRole("row").last()).toHaveText("Served byParasail");
  // Live, background and memory search calls count in the last 24 hours, by model.
  const day = pop.getByRole("region", { name: "Last 24 hours" });
  await expect(day.getByRole("row")).toHaveText(["vendor/chat-model34 calls", "google/gemini-embedding-212 calls"]);
  if (shot) await page.screenshot({ path: shot });

  // The shortcut has the keys when the popover opens: Enter opens the page.
  const link = pop.getByRole("button", { name: "Open OpenRouter credits" });
  await expect(link).toBeFocused();
  await page.keyboard.press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "open_url").map(c => c.args))).toEqual([{ url: "https://openrouter.ai/settings/credits" }]);
  await link.click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "open_url").length)).toBe(2);
  expect(errors).toEqual([]);
});

test("long model ids in the last 24 hours stay on one line inside the popover", async ({ page }) => {
  const long = "deepseek/deepseek-v4.1-flash-1214-preview-extended";
  const served_last_day = [{ model: long, hosts: [{ provider: "Amazon Bedrock", calls: 64_210 }, { provider: "Google Vertex", calls: 1_200 }], calls: 65_410, last: "Amazon Bedrock" }];
  for (const width of [1280, 360]) {
    await page.setViewportSize({ width, height: 800 });
    await openDesktop(page, { credits, usage_details: { ...usage_details, served_last_day } });
    await page.locator(".cr-pill").click();
    const pop = page.getByRole("dialog", { name: "OpenRouter credits" });
    const row = pop.getByRole("region", { name: "Last 24 hours" }).getByRole("row");
    await expect(row.getByRole("rowheader")).toHaveAttribute("title", long);
    await expect(row).toHaveText(`${long}65410 calls`);
    // The id and its calls share one line.
    const tops = await row.evaluate(tr => [...tr.children].filter(c => c.getBoundingClientRect().height > 0).map(c => c.getBoundingClientRect().top));
    expect(Math.max(...tops) - Math.min(...tops)).toBeLessThan(4);
    // No row, in any section, runs past the popover or the window.
    const fit = await pop.evaluate(el => {
      const box = el.getBoundingClientRect();
      const rows = [...el.querySelectorAll("tr")].map(tr => tr.getBoundingClientRect());
      return { pop: el.scrollWidth <= el.clientWidth, rows: rows.every(r => r.right <= box.right + 0.5), window: box.right <= window.innerWidth };
    });
    expect(fit).toEqual({ pop: true, rows: true, window: true });
  }
});

test("a server too old for usage shows only the balance and the shortcut", async ({ page }) => {
  await openDesktop(page, { credits, usage_details: null });
  await page.locator(".cr-pill").click();
  const pop = page.getByRole("dialog", { name: "OpenRouter credits" });
  await expect(pop).toContainText("$13.40 remaining");
  await expect(pop.locator(".cr-sec")).toHaveCount(0);
  await expect(pop.getByRole("button", { name: "Open OpenRouter credits" })).toBeVisible();
});

test("a finished turn reads the usage again", async ({ page }) => {
  await openDesktop(page, { credits, usage_details });
  await page.locator(".cr-pill").click();
  const cost = page.getByRole("region", { name: "Last reply" }).getByRole("row").first();
  await expect(cost).toHaveText("Cost2 calls$0.011");
  await page.evaluate(next => { window.__navigation.respond("usage_details", next); window.__navigation.emit("sessions-changed", ""); },
    { ...usage_details, last_reply: { ...usage_details.last_reply, calls: 1, cost: 0.2 } });
  await expect(cost).toHaveText("Cost1 call$0.20", { timeout: 10_000 });
});
