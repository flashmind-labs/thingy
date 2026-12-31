import { expect, test, type Page } from "@playwright/test";
import { captureRun, openDesktop, pageErrors, runEvents, startReply } from "./harness.ts";

/// The turn's thoughts, texts and tool calls as they stand on the page, in order.
const order = (page: Page) => page.locator("#body .turn").last().evaluate(turn => Array.from(turn.querySelectorAll(".dthink.dstep, .dcoderen.agent, .tool.row"), el => {
  // A thought by its first sentence.
  if (el.classList.contains("dthink")) return `thinking ${/^[^.]*\./.exec(el.querySelector(".tx")?.textContent?.trim() ?? "")?.[0] ?? ""}`;
  if (el.classList.contains("tool")) return "tool";
  return `text ${el.textContent?.trim() ?? ""}`;
}));

const interleaved = [
  "thinking Looking at the inbox.",
  "text Progress so far. Want me to keep going?",
  "tool",
  "thinking Checking the second folder.",
  "text Second pass done.",
];

test("a live turn shows each step where it happened", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { open_session: [], session_agents: [], session_files: [], session_sources: [] });
  const send = await startReply(page, "Tidy my inbox");

  await send({ kind: "reasoning", delta: "Looking at the inbox." });
  await send({ kind: "text", segment: 0, html: "<p>Progress so far. Want me to keep going?</p>" });
  await send({ kind: "tool_started", call_id: "call-1", name: "web_search", description: "Search mail" });
  await send({ kind: "tool_result", call_id: "call-1", name: "web_search", success: true, file: null, images: [], products: null, cards: null, chart: null });
  await send({ kind: "reasoning", delta: "Checking the second folder." });
  // The thought being written shows as the live line; the one before it folded.
  await expect(page.locator(".dlive .lb")).toHaveText("Checking the second folder.");
  await expect(page.locator(".dthink.dstep.live")).toHaveCount(0);
  await expect(page.locator(".dthink.dstep")).not.toHaveClass(/open/);
  await send({ kind: "text", segment: 1, html: "<p>Second pass done.</p>" });

  const texts = page.locator("#body .turn .dcoderen.agent");
  await expect(texts).toHaveCount(2);
  await expect(texts.nth(1)).toHaveText("Second pass done.");
  // While it runs, the latest call stays where it ran, even after text
  // follows it, so its box has nothing to fold.
  await expect.poll(() => order(page)).toEqual(interleaved);
  await expect(page.locator("#body .tools .hd[data-turn]")).toHaveCount(0);

  // Done, the call folds under its box's line; a box of only a thought shows it.
  await send({ kind: "finished", status: "completed" });
  await expect(page.locator("#body .tools .hd[data-turn]")).toHaveAttribute("aria-expanded", "false");
  await expect.poll(() => order(page)).toEqual([interleaved[0], interleaved[1], interleaved[4]]);
  await page.locator("#body .tools .hd[data-turn]").click();
  await expect.poll(() => order(page)).toEqual(interleaved);
  await expect(page.locator(".dthink.dstep.open")).toHaveCount(0);
  expect(errors).toEqual([]);
});

/// What the native side is asked to show for finished replies.
const readyReplies = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "reply_ready").map(call => call.args));

test("a reply that finishes in another chat asks for a system notification, and a routine's does not", async ({ page }) => {
  await openDesktop(page, { open_session: [], session_agents: [], session_files: [], session_sources: [], list_sessions: [{ id: "live-chat", title: "Inbox", updated_at: 1 }] });
  const send = await startReply(page, "Tidy my inbox");
  await send({ kind: "started", run_id: "run-1", session_id: "live-chat" });

  // The harness keeps one run's sender at a time: this one stays with its chat.
  const inbox = await page.evaluateHandle(() => Reflect.get(window, "runEvent"));

  await page.evaluate(() => { Reflect.deleteProperty(window, "runEvent"); window.__navigation.respond("active_run", { id: "run-2", scheduled: "Morning digest" }); });
  await captureRun(page, "follow_run");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "routine-chat" } }));
  const sendRoutine = await runEvents(page);
  await sendRoutine({ kind: "started", run_id: "run-2", session_id: "routine-chat" });

  await page.evaluate(() => { window.__navigation.respond("active_run", null); window.__navigation.open({ chat: { session: "third-chat" } }); });
  await expect.poll(() => page.locator("#body .turn").count()).toBe(0);
  await sendRoutine({ kind: "finished", status: "completed" });
  await inbox.evaluate(sender => {
    sender({ kind: "text", segment: 0, html: "<p>Looking now.</p>" });
    sender({ kind: "tool_started", call_id: "c1", name: "gmail_search", description: "Search mail", parent: null });
    sender({ kind: "text", segment: 1, html: "<p>Archived <strong>12</strong> emails.</p><ul><li>Two need you.</li></ul><pre><code>ids</code></pre>" });
    sender({ kind: "finished", status: "completed" });
  });

  await expect.poll(() => readyReplies(page)).toEqual([{ session: "live-chat", runId: "run-1", title: "Inbox", body: "Archived 12 emails. Two need you." }]);
});
