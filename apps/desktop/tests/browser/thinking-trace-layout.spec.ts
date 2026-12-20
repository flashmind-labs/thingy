import { expect, test, type Locator, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const search = { name: "web_search", label: "Search mail", success: true, route: null, file: null, images: [], products: null, cards: null, chart: null };

/// Waits out a fold's transition and the frames after it.
const settle = (page: Page) => page.evaluate(() => new Promise<void>(resolve => setTimeout(() => requestAnimationFrame(() => resolve()), 400)));

/// How `thought` sits: its text's bottom, its own bottom, and the top of whatever
/// the chat draws next, a later row in its turn or the next message.
const layout = (thought: Locator) => thought.evaluate(el => {
  const text = el.querySelector(".tx")?.getBoundingClientRect().bottom ?? Number.NaN;
  const own = el.getBoundingClientRect().bottom;
  const later = Array.from(document.querySelectorAll("#body .turn *"))
    .filter(other => other.matches(".dthink, .dtrun, .tool.row, .dcoderen") && el.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING && !el.contains(other))
    .map(other => other.getBoundingClientRect())
    .filter(rect => rect.height > 0);
  return { text, own, next: later.length ? Math.min(...later.map(rect => rect.top)) : Number.POSITIVE_INFINITY };
});

/// The thought holds its whole text, and what comes after starts below it.
async function takesItsSpace(thought: Locator) {
  const { text, own, next } = await layout(thought);
  expect(text).toBeLessThanOrEqual(own + 1);
  expect(own).toBeLessThanOrEqual(next + 1);
}

/// Hooks `send_prompt` so a test can feed the reply's events.
async function feedReplies(page: Page) {
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "turnEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(command, args);
    };
  });
}

async function ask(page: Page, text: string) {
  await page.locator("#ask").fill(text);
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "turnEvent"))).toBe("function");
  return (event: unknown) => page.evaluate(value => Reflect.get(window, "turnEvent")(value), event);
}

test("an opened thought pushes the rows and messages after it down", async ({ page }) => {
  const errors = pageErrors(page);
  const turns = [
    { role: "user", text: "Read my mail", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "thinking", text: "Looking at the inbox. ".repeat(80) }, { kind: "tool", ...search }, { kind: "tool", ...search }, { kind: "thinking", text: "Short." }, { kind: "text", html: "<p>Done.</p>" }], replies: [], model: "" },
    { role: "user", text: "Next question", at: 2, images: [], model: "", thinking: "" },
  ];
  await openDesktop(page, { status: linked, open_session: turns, session_agents: [], session_files: [], session_sources: [], list_apps: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await page.locator("#body .tools .hd[data-turn]").first().click();
  const thought = page.locator(".dthink.dstep").first();
  const after = page.locator("#body .turn .dcoderen.user").last();
  await settle(page);
  const [closed, nextBefore] = [(await thought.boundingBox())?.height ?? 0, (await after.boundingBox())?.y ?? 0];

  await thought.locator("> button").click();
  await expect(thought).toHaveClass(/open/);
  await settle(page);
  await takesItsSpace(thought);
  const opened = (await thought.boundingBox())?.height ?? 0;
  expect(opened).toBeGreaterThan(closed + 100);
  expect((await after.boundingBox())?.y ?? 0).toBeGreaterThanOrEqual(nextBefore + opened - closed - 2);

  await thought.locator("> button").click();
  await expect(thought).not.toHaveClass(/open/);
  await settle(page);
  expect((await thought.boundingBox())?.height ?? 0).toBe(closed);
  expect(errors).toEqual([]);
});

test("a thought being written grows in place and the chat stays at its end", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { status: linked, open_session: [], session_agents: [], session_files: [], session_sources: [], list_apps: [] });
  await feedReplies(page);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  const send = await ask(page, "Tidy my inbox");

  await send({ kind: "reasoning", delta: "Looking at the inbox." });
  await page.locator("#body .tools .hd[data-turn]").click();
  const live = page.locator(".dthink.dstep.live");
  await expect(live).toHaveClass(/open/);
  const small = (await live.boundingBox())?.height ?? 0;
  await send({ kind: "reasoning", delta: "\nMore to read.".repeat(6) });
  await expect.poll(async () => (await live.boundingBox())?.height ?? 0).toBeGreaterThan(small + 60);
  await settle(page);
  await takesItsSpace(live);

  await send({ kind: "reasoning", delta: "\nStill reading.".repeat(30) });
  await settle(page);
  await takesItsSpace(live);
  const atEnd = () => page.locator("#body").evaluate(body => body.scrollHeight - body.scrollTop - body.clientHeight < 4);
  await expect.poll(atEnd).toBe(true);
  expect(errors).toEqual([]);
});

test("a thought being written in the bar takes its space", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { status: { ...linked, live: true, session: "chat-live" }, live_chats: [], open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  await feedReplies(page);
  await page.evaluate(() => window.__navigation.emit("bar-shown", null));
  const send = await ask(page, "What is new?");

  await send({ kind: "started", run_id: "run-1" });
  await send({ kind: "reasoning", delta: "Opening the page.".repeat(4) + "\nMore to read.".repeat(8) });
  await send({ kind: "tool_started", call_id: "call-1", name: "web_search", description: "Read the page" });
  const thought = page.locator("#body .turn .dthink.dstep").first();
  await expect(page.locator("#body .turn .tool.row")).toBeVisible();
  await thought.locator("> button").click();
  await expect(thought).toHaveClass(/open/);
  await settle(page);
  await takesItsSpace(thought);
  expect(errors).toEqual([]);
});
