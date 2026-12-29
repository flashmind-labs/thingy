import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("chat updates keep the composer, draft, caret and scroll", async ({ page }) => {
  const history = [{ role: "user", text: "Explain", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: "<p>Answer</p>" }], replies: [], model: "" }];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const ask = page.locator("#ask"), body = page.locator("#body");
  await expect(page.locator(".dcoderen.agent")).toContainText("Answer");
  await ask.fill("draft text");
  await ask.evaluate(el => { if (el instanceof HTMLTextAreaElement) { el.setSelectionRange(2, 5); Reflect.set(window, "chatComposer", el); } });
  await body.evaluate(el => { el.style.height = "40px"; el.style.flex = "0 0 40px"; el.style.overflow = "auto"; el.scrollTop = el.scrollHeight; el.dispatchEvent(new Event("scroll")); el.scrollTop = 10; el.dispatchEvent(new Event("scroll")); });
  await page.evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => resolve())));
  const top = await body.evaluate(el => el.scrollTop);
  await page.evaluate(() => window.__navigation.emit("sessions-changed", "chat-example"));
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").length)).toBeGreaterThan(1);
  expect(await ask.evaluate(el => el === Reflect.get(window, "chatComposer") && document.activeElement === el && el instanceof HTMLTextAreaElement && el.value === "draft text" && el.selectionStart === 2 && el.selectionEnd === 5)).toBe(true);
  await expect(body).toHaveJSProperty("scrollTop", top);
  await expect(page.getByRole("separator", { name: "Resize the prompt" })).toBeVisible();
});

test("an image sent into a reply shows as sending with its words, then in the chat", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "steer_run_with") return new Promise<T>(resolve => { Reflect.set(window, "takeIt", () => resolve("taken" as T)); });
      if (command !== "send_prompt") return invoke<T>(command, args);
      const channel = args?.onEvent;
      Reflect.set(window, "turnEvent", (event: unknown) => { if (channel && typeof channel === "object" && "onmessage" in channel && typeof channel.onmessage === "function") channel.onmessage(event); });
      return new Promise<T>(() => {});
    };
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const ask = page.locator("#ask");
  await ask.fill("Find flights");
  await ask.press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "turnEvent"))).toBe("function");
  await page.evaluate(() => Reflect.get(window, "turnEvent")({ kind: "started", run_id: "run-1" }));

  await ask.fill("This fare is cheaper");
  await ask.evaluate(async el => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 40;
    const png = await new Promise<Blob>(done => canvas.toBlob(blob => done(blob!)));
    const data = new DataTransfer();
    data.items.add(new File([png], "fare.png", { type: "image/png" }));
    el.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, clipboardData: data }));
  });
  await expect(page.locator("#thumbs .dthumb")).toHaveCount(1);
  await expect(page.locator("#bar .dhints")).toContainText("send to the reply");
  await ask.press("Enter");

  const row = page.locator("#queue .it.sending").filter({ hasText: "This fare is cheaper" });
  await expect(row.getByRole("img", { name: "Image 1" })).toBeVisible();
  await expect(page.locator("#thumbs")).toHaveCount(0);

  await page.evaluate(() => Reflect.get(window, "takeIt")());
  await expect(page.locator("#queue .it")).toHaveCount(0);
  await expect(page.locator("#body .dpics img")).toHaveCount(1);
  await expect(page.locator("#body")).toContainText("Sent during the reply");
  await expect(page.locator("#stopRun")).toBeVisible();
});

test("running chat retains its React-owned body across bar navigation", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: "chat-example" }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  await page.evaluate(() => { const invoke = window.__TAURI__.core.invoke; window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => command === "send_prompt" ? new Promise<T>(() => {}) : invoke<T>(command, args); });
  await page.evaluate(() => window.__navigation.emit("bar-shown", "open"));
  await page.locator("#ask").fill("Running request");
  await page.locator("#ask").press("Enter");
  await expect(page.locator("#stopRun")).toBeVisible();
  await page.locator("#body").evaluate(el => Reflect.set(window, "runningChatBody", el));
  await page.evaluate(() => window.__navigation.emit("bar-shown", "memories"));
  await expect(page.getByPlaceholder("Search memories")).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("bar-shown", "open"));
  await expect(page.locator("#body")).toContainText("Running request");
  expect(await page.locator("#body").evaluate(el => el === Reflect.get(window, "runningChatBody"))).toBe(true);
});

test("composer defaults thinking to Settings without Auto and switches models across turns", async ({ page }) => {
  const owner = {
    can_change: true,
    chat: { model: "openai/gpt-6.3-astra", default: "openai/gpt-6.3-astra", picked: false, thinking: "medium", default_thinking: "low" },
    voice: { model: "deepseek/deepseek-v4.1-flash-1214", default: "deepseek/deepseek-v4.1-flash-1214", picked: false, thinking: null, default_thinking: "low" },
    background: null,
    suggested: ["openai/gpt-6.3-astra", "anthropic/claude-sonnet-5.6"],
    jobs: [],
  };
  const choices = {
    models: [
      { id: "openai/gpt-6.3-astra", name: "OpenAI: GPT-6.3 Astra", context_length: 400_000, input_price: 1.25, output_price: 10, images: true, audio: false, suggested: true, first_token_ms: 400, reasoning: true },
      { id: "anthropic/claude-sonnet-5.6", name: "Anthropic: Claude Sonnet 5.6", context_length: 200_000, input_price: 2, output_price: 10, images: true, audio: false, suggested: false, first_token_ms: null, reasoning: true },
      { id: "openai:gpt-6.2-sol", name: "ChatGPT: GPT-6.2-Sol", context_length: 400_000, input_price: null, output_price: null, images: true, audio: false, suggested: true, first_token_ms: null, reasoning: true },
    ],
    decision_models: [],
  };
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    owner_models: owner,
    owner_model_choices: choices,
    open_session: [],
    session_agents: [],
    session_files: [],
    session_sources: [],
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: null } }));

  // Combined Beep-style picker defaults to Settings' model and thinking level with no Auto option.
  const modelBtn = page.locator("#modelAsk");
  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: Medium (default)");
  await expect(page.locator("#thinkAsk")).toHaveCount(0);

  await modelBtn.click();
  const dialog = page.getByRole("dialog", { name: "Model and thinking" });
  await expect(dialog).toBeVisible();
  const thinkingGroup = dialog.getByRole("radiogroup", { name: "Thinking" });
  await expect(thinkingGroup.getByRole("radio", { name: /Auto/ })).toHaveCount(0);
  await expect(thinkingGroup.getByRole("radio", { name: /Default/ })).toHaveAttribute("aria-checked", "true");

  await expect(thinkingGroup.getByRole("radio")).toHaveText([/Default/, "Off", "Minimal", "Low", "Medium", "High", "Extra high", "Max"]);

  // On a narrow screen every level still shows.
  const wide = page.viewportSize()!;
  await page.setViewportSize({ width: 390, height: 780 });
  await expect(thinkingGroup.getByRole("radio", { name: "Max" })).toBeInViewport({ ratio: 1 });
  await page.setViewportSize(wide);

  // Picking a thinking level updates it in place without closing the popover.
  await thinkingGroup.getByRole("radio", { name: "Extra high" }).click();
  await expect(dialog).toBeVisible();
  await expect(thinkingGroup.getByRole("radio", { name: "Extra high" })).toHaveAttribute("aria-checked", "true");
  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: Extra high");

  // Search and pick a different model for turn 1 (picking a model closes the popover).
  await dialog.getByRole("combobox", { name: "Search models" }).fill("sonnet");
  await dialog.getByRole("option", { name: /Claude Sonnet 5\.6/ }).click();
  await expect(dialog).toHaveCount(0);
  await expect(modelBtn).toHaveAccessibleName("Model: Claude Sonnet 5.6, Thinking: Extra high");

  const sent = () => page.evaluate(() =>
    window.__navigation.calls()
      .filter(call => call.command === "send_prompt")
      .map(call => ({ thinking: call.args.thinking ?? null, model: call.args.model ?? null })),
  );
  await page.locator("#ask").fill("Turn one");
  await page.locator("#ask").press("Enter");
  await expect.poll(sent).toEqual([{ thinking: "xhigh", model: "anthropic/claude-sonnet-5.6" }]);

  // Switch back to default model on turn 2 in the same chat.
  await modelBtn.click();
  await page.getByRole("option", { name: /Default.*GPT 6\.3 Astra/ }).click();
  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: Extra high");
  await page.locator("#ask").fill("Turn two");
  await page.locator("#ask").press("Enter");
  await expect.poll(sent).toEqual([
    { thinking: "xhigh", model: "anthropic/claude-sonnet-5.6" },
    { thinking: "xhigh", model: null },
  ]);

  // Escape closes the popover without affecting the open chat.
  await modelBtn.click();
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);

  // ⇧⌘M opens and closes the picker, and leaves the keys in the composer.
  const shortcut = test.info().project.name === "Windows" ? "Control+Shift+M" : "Meta+Shift+M";
  await page.locator("#ask").focus();
  await page.keyboard.press(shortcut);
  await expect(dialog.getByRole("combobox", { name: "Search models" })).toBeFocused();
  await page.keyboard.press(shortcut);
  await expect(dialog).toHaveCount(0);
  await expect(page.locator("#ask")).toBeFocused();
  await page.keyboard.press(shortcut);
  await page.keyboard.type("sonnet high");
  await page.keyboard.press("Enter");
  await expect(modelBtn).toHaveAccessibleName("Model: Claude Sonnet 5.6, Thinking: High");
  await expect(page.locator("#ask")).toBeFocused();

  // A ChatGPT plan model thinks at Low at the least.
  await modelBtn.click();
  await dialog.getByRole("button", { name: "ChatGPT" }).click();
  await dialog.getByRole("option", { name: /GPT 6\.2 Sol/ }).click();
  await modelBtn.click();
  await expect(thinkingGroup.getByRole("radio")).toHaveText([/Default/, "Off", "Low", "Medium", "High", "Extra high", "Max"]);
  await page.keyboard.press("Escape");

  // A new chat starts back on Settings' default thinking and model.
  await page.evaluate(() => window.__navigation.open({ chat: { session: null } }));
  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: Medium (default)");
});

test.describe("on a phone", () => {
  test.use({ userAgent: "Mozilla/5.0 (Linux; Android 17; Phone) AppleWebKit/537.36 Chrome/145.0.0.0 Mobile Safari/537.36", viewport: { width: 390, height: 780 } });

  test("a tap on Send shrinks the round button and draws no square over it", async ({ page }) => {
    await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
    await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
    await page.locator("#ask").fill("Hello");
    const send = page.locator("#sendAsk");

    expect(await send.evaluate(el => getComputedStyle(el).getPropertyValue("-webkit-tap-highlight-color"))).toBe("rgba(0, 0, 0, 0)");
    const box = (await send.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await expect.poll(async () => (await send.boundingBox())!.width).toBeLessThan(box.width);
  });

  test("Enter adds a line and Send sends, also into a running reply", async ({ page }) => {
    await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
    await page.evaluate(() => {
      const invoke = window.__TAURI__.core.invoke;
      window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
        if (command !== "send_prompt") return invoke<T>(command, args);
        Reflect.set(window, "sentMessage", args?.message);
        return new Promise<T>(() => {});
      };
    });
    await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
    const ask = page.locator("#ask"), send = page.locator("#sendAsk");
    const sent = () => page.evaluate(() => Reflect.get(window, "sentMessage") ?? null);

    await ask.fill("First line");
    await ask.press("Enter");
    await ask.pressSequentially("Second line");
    await expect(ask).toHaveValue("First line\nSecond line");
    expect(await sent()).toBeNull();

    await send.click();
    await expect.poll(sent).toBe("First line\nSecond line");
    await expect(ask).toHaveValue("");
    await expect(ask).toBeFocused();

    await expect(page.locator("#stopRun")).toBeVisible();
    await ask.fill("One more thing");
    await expect(send).toBeInViewport({ ratio: 1 });
    await expect(page.locator("#bar .dhints kbd")).toHaveCount(0);
    await send.click();
    await expect(page.locator("#queue")).toContainText("One more thing");
    await expect(ask).toHaveValue("");
  });

  test("a reply starts at the chat's left edge, and the closed menu casts no shadow on it", async ({ page }) => {
    const tool = { kind: "tool", name: "memory", label: "Searching", success: true, route: null, shown: null, file: null, images: [], products: null, cards: null, chart: null, choice: null, agent: null, output: "", arguments: null };
    const history = [{ role: "user", text: "Explain", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [tool, { kind: "text", html: "<p>The answer.</p>" }], replies: [], model: "" }];
    await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
    await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

    // The look the app starts with; the full one never had the gap.
    await page.evaluate(() => { document.documentElement.dataset.detail = "simple"; });

    const reply = page.locator(".dcoderen.agent .dreplytext"), left = async (selector: string) => (await page.locator(selector).first().boundingBox())?.x;
    await expect(reply).toContainText("The answer.");
    expect(await left(".dcoderen.agent .dreplytext")).toBe(await left("#pane-box .dinput"));
    expect(await left("#body .turn > .tools")).toBe(await left("#pane-box .dinput"));
    await expect(page.locator(".dreplyface")).toBeHidden();

    const side = page.locator("#side");
    await expect(side).toHaveCSS("box-shadow", "none");
    await page.getByRole("button", { name: "Back", exact: true }).click();
    await expect(side).not.toHaveCSS("box-shadow", "none");
  });
});
