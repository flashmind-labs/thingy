import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const BAR_WIDTH = 680;
const MIN_HEIGHT = 64;
const MAX_HEIGHT = 700;

/// Hooks `resize_bar` so every height request resizes the Playwright viewport,
/// matching the real Tauri window and catching `ResizeObserver` feedback loops.
async function openBarWithLiveResize(page: Page, responses: Record<string, unknown>) {
  await page.setViewportSize({ width: BAR_WIDTH, height: 260 });
  await openDesktop(page, responses);
  let lastHeight = 260;
  await page.exposeFunction("__applyBarHeight", async (height: number) => {
    const clamped = Math.max(MIN_HEIGHT, Math.min(MAX_HEIGHT, Math.round(height)));
    if (clamped === lastHeight) return;
    lastHeight = clamped;
    await page.setViewportSize({ width: BAR_WIDTH, height: clamped });
  });
  await page.goto("https://app.test/index.html");
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    const apply = Reflect.get(window, "__applyBarHeight") as (height: number) => Promise<void>;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      const result = await invoke<T>(command, args);
      if (command === "resize_bar" && typeof args?.room === "number") {
        await apply(args.room);
      }
      return result;
    };
  });
  return () => lastHeight;
}

const settleFrames = (page: Page, count = 8) => page.evaluate(frames => new Promise<void>(resolve => {
  let left = frames;
  const tick = () => {
    if (--left <= 0) return resolve();
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}), count);

test("bar shrinks back after expanding and collapsing a reply's thinking steps", async ({ page }) => {
  const errors = pageErrors(page);
  const currentHeight = await openBarWithLiveResize(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    list_sessions: [],
    live_chats: [],
    open_session: [],
    session_agents: [],
    session_files: [],
    session_sources: [],
  });

  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        return new Promise<T>(resolve => {
          Reflect.set(window, "turnEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
          Reflect.set(window, "finishTurn", () => resolve({ session: "chat-new" } as T));
        });
      }
      return invoke<T>(command, args);
    };
  });

  await page.evaluate(() => window.__navigation.emit("bar-shown", null));
  await page.locator("#ask").fill("short question");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "turnEvent"))).toBe("function");
  const send = (event: unknown) => page.evaluate(value => Reflect.get(window, "turnEvent")(value), event);

  await send({ kind: "started", run_id: "run-1" });
  const longReasoning = Array.from({ length: 12 }, (_, i) => `Step ${i + 1}: analyzing zstd blocks and entropy tables.`).join("\n\n");
  await send({ kind: "reasoning", delta: longReasoning });
  for (let i = 1; i <= 8; i++) {
    await send({ kind: "tool_started", call_id: `call-${i}`, name: "web_search", description: `Check zstd RFC section ${i}` });
    await send({ kind: "tool_result", call_id: `call-${i}`, name: "web_search", success: true, file: null, images: [], products: null, cards: null, chart: null });
  }
  await send({ kind: "text", segment: 0, html: "<p>Yes, zstd uses Huffman coding.</p>" });
  await send({ kind: "done", replies: [], sources: [], files: [], elapsed_ms: 5000 });
  await page.evaluate(() => (Reflect.get(window, "finishTurn") as () => void)());
  await expect(page.locator("#body .dcoderen.agent")).toContainText("Yes, zstd uses Huffman coding.");
  await settleFrames(page);
  const collapsed = currentHeight();
  expect(collapsed).toBeLessThan(350);

  // Expanding the steps grows the bar; collapsing shrinks it back to its compact height.
  const toggle = page.getByRole("button", { name: /Made 8 web requests/ });
  await toggle.click();
  await expect.poll(() => currentHeight()).toBeGreaterThan(collapsed + 50);

  await toggle.click();
  await expect.poll(() => currentHeight()).toBe(collapsed);
  await settleFrames(page);
  expect(currentHeight()).toBe(collapsed);
  expect(errors).toEqual([]);
});

test("the bar's model picker floats over the bar without stretching it, and its model goes with the prompt", async ({ page }) => {
  const errors = pageErrors(page);
  const setting = (model: string) => ({ model, default: model, picked: false, thinking: "medium", default_thinking: "low" });
  const owner = (model: string) => ({ can_change: true, chat: setting(model), voice: setting(model), background: null, suggested: ["openai/gpt-6.3-astra", "anthropic/claude-sonnet-5.6"], jobs: [] });
  const listed = (id: string, name: string) => ({ id, name, context_length: 400_000, input_price: 1, output_price: 10, images: true, audio: false, suggested: true, first_token_ms: null, reasoning: true });
  const currentHeight = await openBarWithLiveResize(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    owner_models: owner("openai/gpt-6.3-astra"),
    owner_model_choices: { models: [...Array.from({ length: 12 }, (_, i) => listed(`openai/gpt-5.${i}`, `OpenAI: GPT-5.${i}`)), listed("openai/gpt-6.3-astra", "OpenAI: GPT-6.3 Astra"), listed("anthropic/claude-sonnet-5.6", "Anthropic: Claude Sonnet 5.6")], decision_models: [] },
    list_sessions: [],
    live_chats: [],
    session_agents: [],
    session_files: [],
    session_sources: [],
  });
  const count = (command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).length, command);

  await page.evaluate(() => window.__navigation.emit("bar-shown", null));
  const pill = page.locator("#modelAsk"), picker = page.getByRole("dialog", { name: "Provider, model and thinking" });
  await expect(pill).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: Medium (default)");
  await expect.poll(currentHeight).toBeLessThan(200);
  const closed = currentHeight();

  // Only the window makes room for the picker: the bar under it stays as it was, and Escape closes it.
  await page.locator("#ask").press("Meta+Shift+m");
  await expect(picker).toBeVisible();
  await expect(picker.getByText(/close$/)).toBeInViewport({ ratio: 1 });
  await expect(picker.getByRole("radio", { name: "Max" })).toBeInViewport({ ratio: 1 });
  await expect.poll(async () => { const box = await picker.boundingBox(); return box !== null && box.height === 340 && box.y + box.height <= currentHeight(); }).toBe(true);
  const barHeight = () => page.locator("#bar").evaluate(el => el.getBoundingClientRect().height);
  expect(await barHeight()).toBe(closed);
  await page.keyboard.press("Escape");
  await expect(picker).toHaveCount(0);
  await expect.poll(currentHeight).toBe(closed);
  await expect(page.locator("#bar")).toHaveJSProperty("style.height", "");
  expect(await count("hide_bar")).toBe(0);

  // Hidden with the picker open, the bar shows again without it, on what Settings says by then.
  await pill.click();
  await expect(picker).toBeVisible();
  await page.evaluate(next => { window.__navigation.emit("bar-hidden", null); window.__navigation.respond("owner_models", next); }, owner("anthropic/claude-sonnet-5.6"));
  await expect(picker).toHaveCount(0);
  await page.evaluate(() => window.__navigation.emit("bar-shown", null));
  await expect(pill).toHaveAccessibleName("Model: Claude Sonnet 5.6 (default), Thinking: Medium (default)");

  await pill.click();
  await picker.getByRole("combobox", { name: "Search models" }).fill("astra");
  await page.keyboard.press("Enter");
  await expect(picker).toHaveCount(0);
  await expect(page.locator("#ask")).toBeFocused();
  await page.locator("#ask").fill("Short question");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.model))).toEqual(["openai/gpt-6.3-astra"]);
  expect(errors).toEqual([]);
});
