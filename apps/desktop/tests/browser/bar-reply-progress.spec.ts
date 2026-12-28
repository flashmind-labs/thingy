import { expect, test } from "@playwright/test";
import { captureRun, openDesktop, pageErrors, runEvents } from "./harness.ts";

test("a prompt sent from the bar shows its reply's progress as it comes, and the bar grows for it", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: true, session: "chat-live" }, live_chats: [], open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  await captureRun(page);
  await page.evaluate(() => window.__navigation.emit("bar-shown", null));
  const ask = page.locator("#ask");
  await ask.fill("https://example.com what is this?");
  await ask.press("Enter");
  const send = await runEvents(page);

  await send({ kind: "started", run_id: "run-1" });
  await send({ kind: "reasoning", delta: "Opening the page." });
  await send({ kind: "tool_started", call_id: "call-1", name: "web_search", description: "Read the page" });
  await expect(page.locator("#body .turn .dthink.dstep")).toBeVisible();
  await expect(page.locator("#body .turn .tool.row")).toBeVisible();
  await send({ kind: "tool_result", call_id: "call-1", name: "web_search", success: true, file: null, images: [], products: null, cards: null, chart: null });
  await send({ kind: "text", segment: 0, html: "<p>It is an example page.</p>" });
  await expect(page.locator("#body .turn .dcoderen.agent")).toHaveText("It is an example page.");

  const heights = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "resize_bar").map(call => Number(call.args.height)));
  await expect.poll(async () => Math.max(...await heights())).toBeGreaterThan(150);
  expect(errors).toEqual([]);
});
