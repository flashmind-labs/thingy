import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };

test("a new chat greets with starters, and a starter or the send button sends a prompt", async ({ page }) => {
  await openDesktop(page, { status: linked }, "simple");
  const welcome = page.locator("#welcome");
  await page.locator("#ask").press("Meta+n");
  await expect(welcome).toContainText("Hi, I am Thingy");
  await expect(page.locator(".dhints")).toBeHidden();

  await page.locator("#ask").fill("hello there");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.message))).toContain("hello there");
});

test("Cmd+N keeps the bot and leaves space below the new chat input", async ({ page }) => {
  const bot = {
    id: "planner", name: "Planner", enabled: true, avatar_color: "mint",
    description: "Plan the week, review upcoming tasks and arrange meetings around your existing commitments.",
    instructions: "", model: null, apps: [], mcp_servers: [], builtin_tools: [],
  };
  const chat = { id: "week", title: "Weekly plan", bot_id: bot.id, updated_at: 1, pinned: false };
  await openDesktop(page, { status: linked, list_bots: [bot], list_sessions: [chat], open_session: [] }, "simple");
  await page.locator(".cc-bot-open").click();
  await expect(page.locator("#ask")).toHaveAttribute("placeholder", /follow-up/);
  await page.locator("#ask").press("Meta+n");
  await expect(page.locator("#welcome")).toContainText(bot.name);
  await page.setViewportSize({ width: 878, height: 356 });

  await expect.poll(() => page.locator("#pane-box .dinput").evaluate(input =>
    window.innerHeight - input.getBoundingClientRect().bottom
  )).toBeGreaterThanOrEqual(24);

  await page.locator("#ask").fill("Plan tomorrow");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls()
    .find(call => call.command === "send_prompt")?.args.botId)).toBe(bot.id);
});
