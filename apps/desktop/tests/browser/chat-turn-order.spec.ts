import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const search = { name: "web_search", label: "Search mail", success: true, route: null, file: null, images: [], products: null, cards: null, chart: null };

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
  await openDesktop(page, { status: linked, open_session: [], session_agents: [], session_files: [], session_sources: [] });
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
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  await page.locator("#ask").fill("Tidy my inbox");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "turnEvent"))).toBe("function");
  const send = (event: unknown) => page.evaluate(value => Reflect.get(window, "turnEvent")(value), event);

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

test("a running turn keeps each finished call between its thoughts", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { status: linked, open_session: [], session_agents: [], session_files: [], session_sources: [] });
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
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  await page.locator("#ask").fill("Read three pages");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "turnEvent"))).toBe("function");
  const send = (event: unknown) => page.evaluate(value => Reflect.get(window, "turnEvent")(value), event);
  const result = { name: "web_search", success: true, file: null, images: [], products: null, cards: null, chart: null };

  for (const [n, word] of ["One", "Two", "Three"].entries()) {
    await send({ kind: "reasoning", delta: `${word}.` });
    await send({ kind: "tool_started", call_id: `call-${n}`, name: "web_search", description: `Search ${word}` });
    if (n < 2) await send({ kind: "tool_result", call_id: `call-${n}`, ...result });
  }

  // Folded, only the call running now shows, under the line that counts them.
  const steps = ["thinking One.", "tool", "thinking Two.", "tool", "thinking Three.", "tool"];
  const fold = page.locator("#body .tools .hd[data-turn]");
  await expect(fold).toContainText("Made 3 web requests");
  await expect.poll(() => order(page)).toEqual(["tool"]);
  const rows = page.locator("#body .turn").last().locator(".tool.row");
  await expect(rows.locator(".dspin")).toHaveCount(1);

  // Opened while it runs, every finished call stays between its thoughts.
  await fold.click();
  await expect.poll(() => order(page)).toEqual(steps);
  await expect(rows.locator(".dok")).toHaveCount(2);
  await expect(rows.nth(2).locator(".dspin")).toHaveCount(1);
  await fold.click();

  await send({ kind: "tool_result", call_id: "call-2", ...result });
  await send({ kind: "text", segment: 0, html: "<p>Read them.</p>" });
  await send({ kind: "finished", status: "completed" });
  await expect.poll(() => order(page)).toEqual(["text Read them."]);
  await page.locator("#body .tools .hd[data-turn]").click();
  await expect.poll(() => order(page)).toEqual([...steps, "text Read them."]);
  expect(errors).toEqual([]);
});

test("a turn reopened from history shows each step where it happened", async ({ page }) => {
  const errors = pageErrors(page);
  const history = [
    { role: "user", text: "Tidy my inbox", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [
      { kind: "thinking", text: "Looking at the inbox." },
      { kind: "text", html: "<p>Progress so far. Want me to keep going?</p>" },
      { kind: "tool", ...search },
      { kind: "thinking", text: "Checking the second folder." },
      { kind: "text", html: "<p>Second pass done.</p>" },
    ], replies: [], model: "" },
  ];
  await openDesktop(page, { status: linked, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  await expect(page.locator("#body .turn .dcoderen.agent")).toHaveCount(2);
  await expect.poll(() => order(page)).toEqual([interleaved[0], interleaved[1], interleaved[4]]);
  await page.locator("#body .tools .hd[data-turn]").click();
  await expect.poll(() => order(page)).toEqual(interleaved);

  // Each thought opens on its own.
  const second = page.locator(".dthink.dstep").nth(1);
  await second.locator("> button").click();
  await expect(second).toHaveClass(/open/);
  await expect(page.locator(".dthink.dstep").first()).not.toHaveClass(/open/);
  await second.locator("> button").click();

  const shot = process.env.TURN_ORDER_SCREENSHOT;
  if (shot && test.info().project.name === "macOS") await page.locator("#body .turn").last().screenshot({ path: shot });
  expect(errors).toEqual([]);
});
