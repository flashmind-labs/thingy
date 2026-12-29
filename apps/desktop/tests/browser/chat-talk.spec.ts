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

for (const from of ["", " from a shared chat"]) test(`speech goes into a running reply, and never answers a card${from}`, async ({ page }) => {
  await startTalk(page, [], { steer_run: "taken" });
  await captureRun(page);
  await hear(page, { kind: "words", text: "Move my meeting." });
  await page.clock.runFor(1100);
  const reply = await runEvents(page);
  await reply({ kind: "started", run_id: "run-1", session_id: "chat-example" });
  await hear(page, { kind: "words", text: " To ten." });
  await page.clock.runFor(1100);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "steer_run").map(c => c.args.message))).toEqual(["To ten."]);

  await reply({ kind: "approval", query_id: "query-1", app: "Example", action: `Update${from}`, fields: [{ label: "Why", value: "Example." }] });
  await expect(page.locator(".dcard")).toBeVisible();
  await hear(page, { kind: "words", text: " Hang on a second." });
  await page.clock.runFor(1100);
  await expect(talk(page)).toContainText("a card waits for your answer");
  await expect(page.locator("#ask")).toHaveValue("Hang on a second.");
  await expect(page.locator(".dcard")).toBeVisible();
  expect(await calls(page, "steer_run")).toBe(1);
  expect(await calls(page, "answer_approval")).toBe(0);
});

for (const from of ["", " from a shared chat"]) test(`a card${from} in the chat's history is not answered by speech either`, async ({ page }) => {
  const card = { role: "approval", query_id: "q1", app: "Storage", action: `rename${from}`, fields: [], arguments: "{}" };
  await startTalk(page, [{ role: "user", text: "Copy the plans", at: 1, images: [], model: "", thinking: "" }, card]);
  await expect(page.locator(".dcard")).toBeVisible();
  await hear(page, { kind: "words", text: "What does that do?" });
  await page.clock.runFor(2000);
  await expect(talk(page)).toContainText("a card waits for your answer");
  await expect(page.locator(".dcard")).toBeVisible();
  expect(await sent(page)).toEqual([]);
});

test("speech still going on holds the message, but noise does not hold it for long", async ({ page }) => {
  await startTalk(page);
  // A provider that writes words as they come: the user is still talking.
  await hear(page, { kind: "words", text: "Tell me about" });
  await page.clock.runFor(900);
  await hear(page, { kind: "level", level: 0.5 });
  await page.clock.runFor(400);
  expect(await sent(page)).toEqual([]);
  await hear(page, { kind: "words", text: " volcanoes." });
  for (let at = 0; at < 12; at++) { await hear(page, { kind: "level", level: 0.5 }); await page.clock.runFor(500); }
  await expect.poll(() => sent(page)).toEqual(["Tell me about volcanoes."]);
});

test("Escape closes find before it ends Talk", async ({ page }) => {
  await startTalk(page);
  const search = page.getByRole("search", { name: "Search conversation" });
  await page.locator("#ask").press("Meta+f");
  await expect(search).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(search).toHaveCount(0);
  await expect(talk(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(talk(page)).toHaveCount(0);
});

test("the first words of a new chat start it, and Talk stays on", async ({ page }) => {
  await page.clock.install();
  await openDesktop(page, { ...quiet, new_chat: null }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: null } }));
  await talkOn(page);
  await expect.poll(() => calls(page, "dictation_start")).toBe(1);
  await hear(page, { kind: "words", text: "Teach me chess." });
  await page.clock.runFor(1100);
  await expect.poll(() => sent(page)).toEqual(["Teach me chess."]);
  await expect(talk(page)).toBeVisible();
  expect(await calls(page, "dictation_cancel")).toBe(0);
});

test("muting and ending let go of the microphone and keep unsent words in the prompt", async ({ page }) => {
  await startTalk(page);
  const ask = page.locator("#ask");
  await hear(page, { kind: "words", text: "Not finished" });
  await page.getByRole("button", { name: "Turn the microphone off" }).click();
  await expect.poll(() => calls(page, "dictation_cancel")).toBe(1);
  await expect(ask).toHaveValue("Not finished");
  await expect(talk(page)).toContainText("Microphone off");
  await page.clock.runFor(5000);
  expect(await sent(page)).toEqual([]);

  await page.getByRole("button", { name: "Turn the microphone on" }).click();
  await expect.poll(() => calls(page, "dictation_start")).toBe(2);
  await hear(page, { kind: "words", text: "yet" });
  await ask.press("Escape");
  await expect(talk(page)).toHaveCount(0);
  await expect(ask).toHaveValue("Not finished yet");
  await expect.poll(() => calls(page, "dictation_cancel")).toBe(2);

  await talkOn(page);
  await expect.poll(() => calls(page, "dictation_start")).toBe(3);
  await hear(page, { kind: "failed", message: "Voice is not set up on your assistant yet." });
  await expect(page.getByRole("alert")).toContainText("Voice is not set up");
  await expect(page.getByRole("button", { name: "Live", exact: true })).toBeVisible();
});

test("a silent microphone and a long quiet are told", async ({ page }) => {
  await page.clock.install();
  await openDesktop(page, quiet, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await talkOn(page);
  await expect.poll(() => calls(page, "dictation_start")).toBe(1);
  await hear(page, { kind: "listening" });
  await hear(page, { kind: "level", level: 0 });
  await page.clock.runFor(6100);
  await expect(talk(page)).toContainText("Your microphone is silent");
  await hear(page, { kind: "level", level: 0.2 });
  await expect(talk(page)).not.toContainText("silent");
  await page.clock.fastForward(31 * 60_000);
  await expect(talk(page)).toHaveCount(0);
  await expect(page.getByRole("alert")).toContainText("half an hour of quiet");
});

test("\"next page\" turns the reply's page, and goes as a message where there is none", async ({ page }) => {
  const html = ["One", "Two", "Three", "Four"].map(name => `<h2>${name}</h2><p>${"Text. ".repeat(80)}</p>`).join("");
  await page.addInitScript(() => localStorage.setItem("thingy.reading", "pages"));
  await startTalk(page, [{ role: "user", text: "Teach me", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html }], replies: [], model: "" }]);
  await page.getByRole("button", { name: "Pages", exact: true }).click();
  const heading = (name: string) => page.locator("#body h2", { hasText: name });
  await expect(heading("One")).toBeVisible();
  await hear(page, { kind: "words", text: "Next page." });
  await page.clock.runFor(1100);
  await expect(heading("Two")).toBeVisible();
  await expect(heading("One")).toBeHidden();
  await hear(page, { kind: "words", text: " Atrás" });
  await page.clock.runFor(1100);
  await expect(heading("One")).toBeVisible();
  expect(await sent(page)).toEqual([]);
  await hear(page, { kind: "words", text: "Go back" });
  await page.clock.runFor(1100);
  await expect.poll(() => sent(page)).toEqual(["Go back"]);
});

test("the Live button opens the meeting panel", async ({ page }) => {
  await openDesktop(page, quiet, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await page.getByRole("button", { name: "Live", exact: true }).click();
  await page.getByRole("menuitem", { name: "Meeting notes" }).click();
  await expect.poll(() => calls(page, "meeting_start")).toBe(1);
  expect(await calls(page, "dictation_start")).toBe(0);
});
