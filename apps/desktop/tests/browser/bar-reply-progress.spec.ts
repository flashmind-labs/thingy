import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

test("a prompt sent from the bar shows its reply's progress as it comes, and the bar grows for it", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: true, session: "chat-live" }, live_chats: [], open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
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
  await page.evaluate(() => window.__navigation.emit("bar-shown", null));
  const ask = page.locator("#ask");
  await ask.fill("https://example.com what is this?");
  await ask.press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "turnEvent"))).toBe("function");
  const send = (event: unknown) => page.evaluate(value => Reflect.get(window, "turnEvent")(value), event);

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

test("after live mode in the bar, Escape starts a new chat whose prompt is sent at once instead of queuing behind live mode's reply", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: true, session: null }, live_chats: [], open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  // Live mode's reply is still followed when live mode ends.
  await page.evaluate(() => window.__navigation.hold("follow_run"));
  await page.evaluate(() => window.__navigation.emit("bar-shown", null));
  await expect(page.locator("#ask")).toBeVisible();
  const view = { kind: "view", phase: "listening", words: "", line: null, prev: null, step: null, speaking: false, pause_sends: false, session: "chat-live", title: null, hold_only: false, finishing: false, sheet: false };
  await page.evaluate(event => window.__navigation.emit("live", event), view);
  await expect(page.locator("#ldock")).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("live", { kind: "sent", session: "chat-live", text: "Like that post", run: "run-live" }));
  await expect(page.locator("#body .turn")).toContainText("Like that post");
  await page.evaluate(() => window.__navigation.emit("live", { kind: "left", draft: null, session: "chat-live", quiet: false, failure: null }));

  await page.evaluate(() => { window.__navigation.emit("bar-hidden", null); window.__navigation.emit("bar-shown", null); });
  await expect(page.locator("#body .turn")).toContainText("Like that post");
  await page.keyboard.press("Escape");
  const ask = page.locator("#ask");
  await expect(ask).toBeVisible();
  await ask.fill("https://example.com what is this?");
  await ask.press("Enter");
  const sent = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.session));
  await expect.poll(sent).toHaveLength(1);
  expect((await sent())[0]).not.toBe("chat-live");
  await expect(page.locator("#body .turn")).toContainText("what is this?");
  await expect(page.locator("#body")).not.toContainText("Like that post");
  expect(errors).toEqual([]);
});
