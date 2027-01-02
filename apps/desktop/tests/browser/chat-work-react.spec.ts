import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors, startReply } from "./harness.ts";

test("a step opens to what it was called with and what it returned", async ({ page }) => {
  const output = JSON.stringify({ results: Array.from({ length: 80 }, (_, i) => ({ title: `Result ${i}`, url: `https://example.com/${i}` })) });
  const step = (query: string) => ({ kind: "tool", name: "web_search", label: null, success: true, route: null, file: null, images: [], products: null, cards: null, chart: null, agent: null, output, arguments: JSON.stringify({ query }) });
  const history = [{ role: "user", text: "Find tea", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [step("green tea"), step("oolong"), { kind: "text", html: "<p>Done.</p>" }], replies: [], model: "", cut_short: false }];
  await openDesktop(page, { open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await page.locator("#body .tools .hd[data-turn]").click();

  const group = page.locator("#body .dtrun");
  await expect(group).toContainText("Searched the web ×2");
  await group.locator("> button").click();
  const row = group.locator(".dcoderen.tool.row").first();
  await expect(row).toContainText("Searched");
  await expect(row).toContainText("“green tea”");

  await row.focus();
  await row.press("Enter");
  await expect(row).toHaveAttribute("aria-expanded", "true");
  const details = page.locator(".dstepd");
  await expect(details).toHaveCount(1);
  await expect(details.locator("dl")).toContainText("query");
  await expect(details.locator("dl")).toContainText("green tea");
  await expect(details.locator("pre")).toContainText("Result 0");
  await expect(details.locator("pre")).not.toContainText("Result 79");
  await details.getByRole("button", { name: "Show more" }).click();
  await expect(details.locator("pre")).toContainText("Result 40");

  await row.press("Enter");
  await expect(details).toHaveCount(0);
  expect(pageErrors(page)).toEqual([]);
});

test("repeated searches on X count as one row with X's logo", async ({ page }) => {
  const step = { kind: "tool", name: "x_search", label: null, success: true, route: null, file: null, images: [], products: null, cards: null, chart: null, agent: null, output: "[]", arguments: null };
  const history = [{ role: "user", text: "Find tea", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [step, step], replies: [], model: "", cut_short: false }];
  await openDesktop(page, { open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await page.locator("#body .tools .hd[data-turn]").click();

  const head = page.locator("#body .dtrun > button");
  await expect(head).toContainText("Searched on ×2");
  await expect(head.getByRole("img", { name: "X", includeHidden: true })).toBeVisible();
  await head.click();
  // Without arguments the logo says all there is to say.
  const row = page.locator("#body .dtrun .dcoderen.tool.row").first();
  await expect(row.locator(".vb")).toHaveText("Searched on");
  await expect(row.locator(".tt")).toHaveText("");
  expect(pageErrors(page)).toEqual([]);
});

test("a running step shows what it was called with before it returns", async ({ page }) => {
  await openDesktop(page, { open_session: [], session_agents: [], session_files: [], session_sources: [] });
  const send = await startReply(page, "Find tea");
  await send({ kind: "tool_started", call_id: "c1", name: "web_search", description: "Searching the web", parent: null });
  await send({ kind: "tool_arguments", call_id: "c1", arguments: JSON.stringify({ query: "green tea" }) });

  const row = page.locator("#body .dcoderen.tool.row");
  await expect(row).toContainText("“green tea”");
  await row.click();
  const details = page.locator(".dstepd");
  await expect(details.locator("dl")).toContainText("green tea");
  await expect(details).toContainText("Still running");

  // A search on X says so with X's logo.
  await send({ kind: "tool_started", call_id: "c2", name: "x_search", description: "Searching X…", parent: null });
  await send({ kind: "tool_arguments", call_id: "c2", arguments: JSON.stringify({ query: "oolong" }) });
  const onX = page.locator("#body .dcoderen.tool.row", { hasText: "“oolong”" });
  await expect(onX).toContainText("Searching on");
  await expect(onX.getByRole("img", { name: "X" })).toBeVisible();
  expect(pageErrors(page)).toEqual([]);
});

test("a saved turn a restart cut off says so under it, with Retry", async ({ page }) => {
  const step = { kind: "tool", name: "web_search", label: null, success: true, route: null, file: null, images: [], products: null, cards: null, chart: null, agent: null, output: "[]", arguments: null };
  const history = [{ role: "user", text: "Find tea", html: "<p>Find tea</p>", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [step], replies: [], model: "", cut_short: true, stopped: "cut_off" }];
  await openDesktop(page, { open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const stopped = page.locator("#body .dstopped");
  await expect(stopped).toContainText("Cut off by a server restart");
  await expect(stopped.getByRole("button", { name: "Retry" })).toBeVisible();
  expect(pageErrors(page)).toEqual([]);
});

test("a saved turn the user stopped shows only Retry", async ({ page }) => {
  const history = [{ role: "user", text: "Find tea", html: "<p>Find tea</p>", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: "<p>Looking.</p>" }], replies: [], model: "", cut_short: true, stopped: "stopped" }];
  await openDesktop(page, { open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const stopped = page.locator("#body .dstopped");
  await expect(stopped.getByRole("button", { name: "Retry" })).toBeVisible();
  await expect(stopped).toHaveText("");
  expect(pageErrors(page)).toEqual([]);
});

test("agents show as one card with their model, and stop from it", async ({ page }) => {
  await openDesktop(page, { open_session: [], session_agents: [], session_files: [], session_sources: [] });
  const send = await startReply(page, "Compare two things");
  await send({ kind: "started", run_id: "run-1" });
  for (const [id, title, model] of [["a1", "Check travel card terms", "anthropic/claude-sonnet-5.6"], ["a2", "Compare cards with no foreign exchange fee across every bank in the list", "openai/gpt-6.3-astra"]]) {
    await send({ kind: "tool_started", call_id: id, name: "spawn_agent", description: title, parent: null });
    await send({ kind: "agent_started", call_id: id, model, task: `${title}. Use official terms and be concise.` });
  }
  await send({ kind: "tool_started", call_id: "a1::c1", name: "web_search", description: "Searching the official terms", parent: "a1" });

  const card = page.locator(".dteam");
  await expect(card).toContainText("2 agents");
  await expect(card).toContainText("Searching the web");
  await expect(card.locator(".model").first()).toContainText("Sonnet");
  await expect(card.getByRole("button", { name: "Stop all" })).toBeVisible();
  await card.locator(".dteam-open").first().click();
  await expect(card.locator(".task")).toContainText("Use official terms");
  await page.emulateMedia({ colorScheme: "dark" });
  await card.screenshot({ path: "test-results/agents.png" });
  expect(await pageErrors(page)).toEqual([]);
});

test("a running reply's clock goes on after the user leaves the chat and comes back", async ({ page }) => {
  await page.clock.install();
  await openDesktop(page, { open_session: [], session_agents: [], session_files: [], session_sources: [] });
  const send = await startReply(page, "Make a video of a lantern");
  await send({ kind: "tool_started", call_id: "c1", name: "video_gen", description: "Making a video…", parent: null });
  await send({ kind: "tool_arguments", call_id: "c1", arguments: JSON.stringify({ name: "Lantern river", prompt: "A lantern", seconds: 5 }) });
  const making = page.getByRole("group", { name: "Lantern river" }).getByRole("status");
  await page.clock.runFor(2_000);
  await expect(making).toContainText(/\ds/);

  // A video being made sends no events, so nothing but coming back redraws the card.
  await page.evaluate(() => window.__navigation.open({ chat: { session: "other-chat" } }));
  await expect(making).toHaveCount(0);
  await page.clock.runFor(60_000);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  await expect(making).toContainText(/1m \d+s/);
  const back = await making.textContent();
  await page.clock.runFor(5_000);
  await expect(making).not.toHaveText(back ?? "");
});
