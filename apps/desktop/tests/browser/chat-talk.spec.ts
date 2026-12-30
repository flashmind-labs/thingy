import { expect, test, type Page } from "@playwright/test";
import { captureRun, openDesktop, pageErrors, runEvents } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const quiet = { status: linked, open_session: [], session_agents: [], session_files: [], session_sources: [], list_apps: [] };

/// Sends `event` down the channel of the last microphone Talk opened.
async function hear(page: Page, event: Record<string, unknown>) {
  await page.evaluate(sent => {
    const channel = window.__navigation.calls().filter(c => c.command === "dictation_start").at(-1)?.args.onEvent;
    if (typeof channel !== "object" || channel === null || !("onmessage" in channel) || typeof channel.onmessage !== "function") throw new Error("no microphone channel");
    channel.onmessage(sent);
  }, event);
}

const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(c => c.command === name).length, command);
const sent = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(c => ["send_prompt", "steer_run"].includes(c.command)).map(c => String(c.args.message)));

/// Picks Talk from the prompt's Live button.
async function talkOn(page: Page) {
  await page.getByRole("button", { name: "Live", exact: true }).click();
  await page.getByRole("menuitem", { name: "Talk" }).click();
}

async function startTalk(page: Page, turns: unknown[] = [], responses: Record<string, unknown> = {}) {
  await page.clock.install();
  await openDesktop(page, { ...quiet, open_session: turns, ...responses }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await talkOn(page);
  await expect.poll(() => calls(page, "dictation_start")).toBe(1);
  await hear(page, { kind: "listening" });
  await hear(page, { kind: "level", level: 0.4 });
}

const talk = (page: Page) => page.getByRole("group", { name: "Talk" });

test("a pause sends what was said, and Talk goes on with what is typed left alone", async ({ page }) => {
  const errors = pageErrors(page);
  await startTalk(page);
  const ask = page.locator("#ask");
  await ask.fill("a draft");
  await hear(page, { kind: "partial", text: "How do heat" });
  await expect(talk(page)).toContainText("How do heat");
  const bar = (await talk(page).boundingBox())!, field = (await ask.boundingBox())!, attach = (await page.locator("#pane-box .dattach").boundingBox())!;
  expect(bar.y + bar.height).toBeLessThanOrEqual(Math.min(field.y, attach.y));
  await expect(ask).toHaveValue("a draft");

  // Words that may still change wait, however long the pause.
  await page.clock.runFor(5000);
  expect(await sent(page)).toEqual([]);
  await hear(page, { kind: "words", text: "How do heat pumps work?" });
  await page.clock.runFor(600);
  // More words before the pause ends are the same message.
  await hear(page, { kind: "words", text: " Keep it short." });
  await page.clock.runFor(600);
  expect(await sent(page)).toEqual([]);
  await page.clock.runFor(600);
  await expect.poll(() => sent(page)).toEqual(["How do heat pumps work? Keep it short."]);

  await expect(talk(page)).toContainText("Listening");
  await expect(ask).toHaveValue("a draft");
  expect(await calls(page, "dictation_cancel")).toBe(0);
  expect(await page.evaluate(() => window.__navigation.calls().find(c => c.command === "dictation_start")?.args.talk)).toBe(true);
  expect(errors).toEqual([]);
});

test("speech goes into a running reply, and never answers a card from a shared chat", async ({ page }) => {
  await startTalk(page, [], { steer_run: "taken" });
  await captureRun(page);
  await hear(page, { kind: "words", text: "Move my meeting." });
  await page.clock.runFor(1100);
  const reply = await runEvents(page);
  await reply({ kind: "started", run_id: "run-1", session_id: "chat-example" });
  await hear(page, { kind: "words", text: " To ten." });
  await page.clock.runFor(1100);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "steer_run").map(c => c.args.message))).toEqual(["To ten."]);

  await reply({ kind: "approval", query_id: "query-1", app: "Example", action: "Update from a shared chat", fields: [{ label: "Why", value: "Example." }] });
  await expect(page.locator(".dcard")).toBeVisible();
  await hear(page, { kind: "words", text: " Hang on a second." });
  await page.clock.runFor(1100);
  await expect(talk(page)).toContainText("a card waits for your answer");
  await expect(page.locator("#ask")).toHaveValue("Hang on a second.");
  await expect(page.locator(".dcard")).toBeVisible();
  expect(await calls(page, "steer_run")).toBe(1);
  expect(await calls(page, "answer_approval")).toBe(0);
});
