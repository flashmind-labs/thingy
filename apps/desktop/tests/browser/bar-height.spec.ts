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
      if (command === "resize_bar" && typeof args?.height === "number") {
        await apply(args.height);
      }
      return result;
    };
  });
  return () => lastHeight;
}

const barHeights = (page: Page) => page.evaluate(() =>
  window.__navigation.calls().filter(call => call.command === "resize_bar").map(call => Number(call.args.height)),
);

const settleFrames = (page: Page, count = 8) => page.evaluate(frames => new Promise<void>(resolve => {
  let left = frames;
  const tick = () => {
    if (--left <= 0) return resolve();
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}), count);

const SHORT_CHAT = [
  { role: "user", text: "how does zstd work? does it use huffman?", at: 1700000000, images: [], model: "", thinking: "" },
  { role: "assistant", steps: [{ kind: "text", html: "<p>Yes. Zstd uses Huffman coding for literals and FSE for sequences.</p>" }], replies: [], model: "" },
];

const RECENT_SESSIONS = [
  { id: "chat-1", title: "Zstd compression", updated_at: 1700000005, pinned: false },
  { id: "chat-2", title: "Rust lifetimes", updated_at: 1700000004, pinned: false },
  { id: "chat-3", title: "SQLite WAL mode", updated_at: 1700000003, pinned: false },
  { id: "chat-4", title: "DNS over HTTPS", updated_at: 1700000002, pinned: false },
];

test("bar shrinks to fit a short chat instead of keeping prior tall window height", async ({ page }) => {
  const errors = pageErrors(page);
  const currentHeight = await openBarWithLiveResize(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: "chat-1" },
    list_sessions: RECENT_SESSIONS,
    live_chats: [],
    open_session: SHORT_CHAT,
    session_agents: [],
    session_files: [],
    session_sources: [],
  });

  // Start with a tall viewport (as after a long chat or expanded thinking trace).
  await page.setViewportSize({ width: BAR_WIDTH, height: MAX_HEIGHT });
  await page.evaluate(() => window.__navigation.emit("bar-shown", "open"));
  await expect(page.locator("#body .dcoderen.agent")).toContainText("Zstd uses Huffman coding");
  await expect.poll(() => currentHeight()).toBeLessThan(350);

  await settleFrames(page);
  expect(currentHeight()).toBeLessThan(350);
  expect(errors).toEqual([]);
});

test("floating overlays (#switcher on Command hold and #quoteChip on selection) do not ratchet bar height", async ({ page }, testInfo) => {
  const errors = pageErrors(page);
  const currentHeight = await openBarWithLiveResize(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: "chat-1" },
    list_sessions: RECENT_SESSIONS,
    live_chats: [],
    open_session: SHORT_CHAT,
    session_agents: [],
    session_files: [],
    session_sources: [],
  });

  await page.evaluate(() => window.__navigation.emit("bar-shown", "open"));
  await expect(page.locator("#body .dcoderen.agent")).toContainText("Zstd uses Huffman coding");
  await settleFrames(page);
  const baseline = currentHeight();
  expect(baseline).toBeGreaterThan(150);
  expect(baseline).toBeLessThan(350);

  // Holding Command/Control mounts the floating `#switcher` strip.
  const commandKey = testInfo.project.name === "Windows" ? "Control" : "Meta";
  await page.keyboard.down(commandKey);
  await expect(page.locator("#switcher")).toBeVisible();
  await settleFrames(page, 12);
  expect(currentHeight()).toBe(baseline);
  await page.keyboard.up(commandKey);
  await expect(page.locator("#switcher")).toHaveCount(0);

  // Selecting reply text mounts the fixed `#quoteChip` button.
  await page.locator("#body .dcoderen.agent p").evaluate(p => {
    const range = document.createRange();
    range.selectNodeContents(p);
    const selection = document.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
    document.dispatchEvent(new Event("selectionchange"));
  });
  await expect(page.locator("#quoteChip")).toBeVisible();
  await settleFrames(page, 12);
  expect(currentHeight()).toBe(baseline);

  expect(Math.max(...await barHeights(page))).toBeLessThan(350);
  expect(errors).toEqual([]);
});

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
