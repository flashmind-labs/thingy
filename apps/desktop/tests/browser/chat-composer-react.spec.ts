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

test("chat shell keeps the shared bar root through navigation", async ({ page }) => {
  const history = [{ role: "user", text: "Explain", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: "<p>Answer</p>" }], replies: [], model: "" }];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#ask")).toBeVisible();
  await page.locator("#bar > [data-bar-page]").evaluate(el => Reflect.set(window, "chatPageHost", el));
  await page.locator("#ask").fill("A draft");
  await expect(page.locator("#bar .dhints")).toContainText("ask");
  await page.evaluate(() => window.__navigation.open("memories"));
  await expect(page.getByPlaceholder("Search memories")).toBeVisible();
  expect(await page.locator("#bar > [data-bar-page]").evaluate(el => el === Reflect.get(window, "chatPageHost"))).toBe(true);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#ask")).toBeVisible();
  expect(await page.locator("#bar > [data-bar-page]").evaluate(el => el === Reflect.get(window, "chatPageHost"))).toBe(true);
  await expect(page.locator("#body")).toContainText("Answer");
});

test("bar chat keeps hints and measures its shared shell", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  const ask = page.locator("#ask");
  await expect(ask).toBeVisible();
  await ask.fill("A question");
  await expect(page.locator("#bar .dhints")).toContainText("ask");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "resize_bar").map(call => Number(call.args.height)).at(-1) ?? 0)).toBeGreaterThan(50);
});

test("leaving live chat removes its dock when switching pages", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: true, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#ask")).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("live", { kind: "view", phase: "listening", words: "", line: null, prev: null, step: null, speaking: false, pause_sends: false, session: null, title: null, hold_only: false, finishing: false, sheet: false }));
  await expect(page.locator("#ldock")).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("bar-shown", "memories"));
  await expect(page.getByPlaceholder("Search memories")).toBeVisible();
  await expect(page.locator("#ldock")).toHaveCount(0);
});

test("chat queue updates keep the prompt and running controls mounted", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => { const invoke = window.__TAURI__.core.invoke; window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => command === "send_prompt" ? new Promise<T>(() => {}) : invoke<T>(command, args); });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const ask = page.locator("#ask");
  await ask.fill("First request");
  await ask.press("Enter");
  await expect(page.locator("#stopRun")).toBeVisible();
  await ask.fill("First queued");
  await ask.press("Enter");
  const first = page.locator("#queue .it").filter({ hasText: "First queued" });
  await first.evaluate(el => Reflect.set(window, "queuedFirst", el));
  await ask.fill("Second queued");
  await ask.press("Enter");
  expect(await first.evaluate(el => el === Reflect.get(window, "queuedFirst"))).toBe(true);
  await expect(page.locator("#stopRun")).toBeVisible();
  await page.locator("#queue .it").filter({ hasText: "Second queued" }).getByRole("button", { name: "Edit" }).click();
  await expect(ask).toHaveValue("Second queued");
  await expect(ask).toBeFocused();
  await expect(first).toBeVisible();
});

test("a prompt sent into a running reply can be taken back with x and is not sent when the reply ends", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke, prompts: string[] = [], dropped: unknown[] = [];
    let ended: ((value: string) => void) | null = null;
    Reflect.set(window, "prompts", prompts);
    Reflect.set(window, "dropped", dropped);
    // The server holds a prompt sent into the reply until it is dropped, which answers it `ended`.
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        prompts.push(String(args.message));
        Reflect.set(window, "turnEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      if (command === "steer_run") return new Promise<T>(resolve => { ended = value => resolve(value as T); });
      if (command === "drop_steer") { dropped.push(args); ended?.("ended"); return "dropped" as T; }
      return invoke<T>(command, args);
    };
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const ask = page.locator("#ask");
  await ask.fill("Write the report");
  await ask.press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "turnEvent"))).toBe("function");
  const emit = (event: unknown) => page.evaluate(value => Reflect.get(window, "turnEvent")(value), event);
  await emit({ kind: "started", run_id: "run-1" });

  await ask.fill("Keep it to one page");
  await ask.press("Enter");
  const row = page.locator("#queue .it.sending").filter({ hasText: "Keep it to one page" });
  await expect(row).toBeVisible();
  await row.getByRole("button", { name: "Take back" }).click();
  await expect(page.locator("#queue .it")).toHaveCount(0);

  await emit({ kind: "finished", status: "completed" });
  await expect(page.locator("#stopRun")).toHaveCount(0);
  await page.waitForTimeout(100);
  expect(await page.evaluate(() => Reflect.get(window, "prompts"))).toEqual(["Write the report"]);
  expect(await page.evaluate(() => Reflect.get(window, "dropped"))).toEqual([{ runId: "run-1", message: "Keep it to one page" }]);
});

test("go on typed while a paused reply runs lets it go on instead of queueing", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke, said: string[] = [];
    Reflect.set(window, "goOnSaid", said);
    // The Mac takes "go on" as going on; anything else is not.
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "send_prompt") return new Promise<T>(() => {});
      if (command === "desktop_go_on_said") { const text = String(args?.text); said.push(text); return (text === "go on") as T; }
      return invoke<T>(command, args);
    };
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const ask = page.locator("#ask");
  await ask.fill("Fill in the form");
  await ask.press("Enter");
  await expect(page.locator("#stopRun")).toBeVisible();
  await ask.fill("go on");
  await ask.press("Enter");
  await expect(ask).toHaveValue("");
  await expect(page.locator("#queue .it")).toHaveCount(0);
  await ask.fill("And then the next one");
  await ask.press("Enter");
  await expect(page.locator("#queue .it").filter({ hasText: "And then the next one" })).toBeVisible();
  expect(await page.evaluate(() => Reflect.get(window, "goOnSaid"))).toEqual(["go on", "And then the next one"]);
});

test("with an older server, images and files sent during a reply wait in the queue with their words", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke, prompts: unknown[] = [];
    Reflect.set(window, "prompts", prompts);
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "steer_run_with") return "unsupported" as T;
      if (command !== "send_prompt") return invoke<T>(command, args);
      const channel = args?.onEvent;
      prompts.push({ message: args?.message, images: Array.isArray(args?.images) ? args.images.length : 0, files: Array.isArray(args?.files) ? args.files.length : 0 });
      Reflect.set(window, "turnEvent", (event: unknown) => { if (channel && typeof channel === "object" && "onmessage" in channel && typeof channel.onmessage === "function") channel.onmessage(event); });
      return new Promise<T>(() => {});
    };
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const ask = page.locator("#ask");
  await ask.fill("Find flights");
  await ask.press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "turnEvent"))).toBe("function");
  const emit = (event: unknown) => page.evaluate(value => Reflect.get(window, "turnEvent")(value), event);
  await emit({ kind: "started", run_id: "run-1" });

  await ask.fill("This fare is cheaper");
  await ask.evaluate(async el => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 40;
    const cx = canvas.getContext("2d")!;
    cx.fillStyle = "#4a7";
    cx.fillRect(0, 0, 40, 40);
    const png = await new Promise<Blob>(done => canvas.toBlob(blob => done(blob!)));
    const data = new DataTransfer();
    data.items.add(new File([png], "fare.png", { type: "image/png" }));
    data.items.add(new File(["sample"], "rules.txt", { type: "text/plain" }));
    el.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, clipboardData: data }));
  });
  await expect(page.locator("#thumbs .dthumb")).toHaveCount(1);
  await expect(page.locator("#thumbs")).toContainText("rules.txt");
  await ask.press("Enter");

  const row = page.locator("#queue .it").filter({ hasText: "This fare is cheaper" });
  await expect(page.locator("#thumbs")).toHaveCount(0);
  await expect(ask).toHaveValue("");
  await expect(row.getByRole("img", { name: "Image 1" })).toBeVisible();
  await expect(row).toContainText("rules.txt");

  await row.getByRole("button", { name: "Edit" }).click();
  await expect(ask).toHaveValue("This fare is cheaper");
  await expect(page.locator("#thumbs .dthumb")).toHaveCount(1);
  await ask.press("Enter");
  await expect(row).toBeVisible();

  await emit({ kind: "finished", status: "completed" });
  await expect(page.locator("#queue .it")).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => Reflect.get(window, "prompts"))).toEqual([{ message: "Find flights", images: 0, files: 0 }, { message: "This fare is cheaper", images: 1, files: 1 }]);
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

test("attachment updates keep the chat draft and focus", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const ask = page.locator("#ask");
  await expect(ask).toHaveAttribute("placeholder", "Ask a follow-up…");
  await ask.fill("A draft");
  await ask.evaluate(el => { if (el instanceof HTMLTextAreaElement) { el.setSelectionRange(1, 3); Reflect.set(window, "attachmentDraft", el); } const data = new DataTransfer(); data.items.add(new File(["sample"], "example.txt", { type: "text/plain" })); el.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, clipboardData: data })); });
  await expect(page.locator("#thumbs")).toContainText("example.txt");
  await expect(ask).toHaveAttribute("placeholder", "Ask about this file…");
  expect(await ask.evaluate(el => el === Reflect.get(window, "attachmentDraft") && document.activeElement === el && el instanceof HTMLTextAreaElement && el.selectionStart === 1 && el.selectionEnd === 3)).toBe(true);
  await page.getByRole("button", { name: "Remove example.txt" }).click();
  await expect(page.locator("#thumbs")).toHaveCount(0);
  await expect(ask).toHaveAttribute("placeholder", "Ask a follow-up…");
  await expect(ask).toHaveValue("A draft");
  await expect(ask).toBeFocused();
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

test("bar sizing observes turn boxes inside React hosts", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.addInitScript(() => {
    const Native = window.ResizeObserver, observed = new WeakSet<Element>();
    Reflect.set(window, "observedChatBoxes", observed);
    window.ResizeObserver = class extends Native { override observe(target: Element, options?: ResizeObserverOptions) { observed.add(target); super.observe(target, options); } };
  });
  await page.goto("https://app.test/index.html");
  await page.evaluate(() => { const invoke = window.__TAURI__.core.invoke; window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => command === "send_prompt" ? new Promise<T>(() => {}) : invoke<T>(command, args); });
  await page.locator("#ask").fill("Observe this turn");
  await page.locator("#ask").press("Enter");
  await expect(page.locator("#body .turn")).toBeVisible();
  await expect.poll(() => page.locator("#body .turn").evaluate(el => Reflect.get(window, "observedChatBoxes").has(el))).toBe(true);
});

test("composer overlay keeps paste pills and code outline through detach and reattach", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const ask = page.locator("#ask");
  await ask.fill("Explain\n\n\n");
  await ask.evaluate(el => {
    if (!(el instanceof HTMLTextAreaElement)) return;
    el.setSelectionRange(el.value.length, el.value.length);
    const data = new DataTransfer(); data.setData("text/plain", Array.from({ length: 12 }, (_, index) => `line ${index}`).join("\n"));
    el.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }));
  });
  const layer = page.locator(".cx-layer");
  await expect(layer.locator(".cx-pill")).toHaveCount(1);
  await expect(layer.locator(".cx-code")).toHaveCount(1);
  await ask.evaluate(el => {
    const box = el.parentElement?.querySelector(".cx-pill")?.getBoundingClientRect();
    if (box) el.dispatchEvent(new MouseEvent("click", { bubbles: true, clientX: box.left + 1, clientY: box.top + 1 }));
  });
  await expect(page.locator(".cx-pop")).toContainText("Pasted text");
  await ask.press("Escape");
  await expect(page.locator(".cx-pop")).toHaveCount(0);
  await ask.evaluate(el => { Reflect.set(window, "composeField", el); Reflect.set(window, "composeParent", el.parentElement); el.parentElement?.remove(); });
  await expect.poll(() => page.evaluate(() => (Reflect.get(window, "composeField") as HTMLElement).isConnected)).toBe(false);
  await page.evaluate(() => document.querySelector("#bar")?.append(Reflect.get(window, "composeParent")));
  await expect(layer.locator(".cx-pill")).toHaveCount(1);
  await expect(layer.locator(".cx-code")).toHaveCount(1);
  expect(await ask.evaluate(el => el === Reflect.get(window, "composeField"))).toBe(true);
  await ask.evaluate(el => {
    const box = el.parentElement?.querySelector(".cx-pill")?.getBoundingClientRect();
    if (box) el.dispatchEvent(new MouseEvent("click", { bubbles: true, clientX: box.left + 1, clientY: box.top + 1 }));
  });
  await page.locator(".cx-pop").getByRole("button", { name: "Expand" }).click();
  await expect(ask).toHaveValue(/line 0.*line 11/s);
  await expect(ask).toBeFocused();
  await expect(page.locator(".cx-pop")).toHaveCount(0);
});

test("file drag overlay stays mounted until the pointer leaves", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#ask")).toBeVisible();
  await page.evaluate(() => {
    const data = new DataTransfer(); data.items.add(new File(["data"], "example.txt"));
    const bar = document.querySelector("#bar");
    bar?.dispatchEvent(new DragEvent("dragover", { bubbles: true, cancelable: true, dataTransfer: data }));
    Reflect.set(window, "dropOverlay", document.querySelector("#ddrop"));
    bar?.dispatchEvent(new DragEvent("dragover", { bubbles: true, cancelable: true, dataTransfer: data }));
  });
  const overlay = page.locator("#ddrop");
  await expect(overlay).toContainText("Drop images or files to ask about them");
  expect(await overlay.evaluate(el => el === Reflect.get(window, "dropOverlay"))).toBe(true);
  await page.evaluate(() => document.querySelector("#bar")?.dispatchEvent(new DragEvent("dragleave", { bubbles: true })));
  await expect(overlay).toHaveCount(0);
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

  // Picking a thinking level updates it in place without closing the popover.
  await thinkingGroup.getByRole("radio", { name: "High" }).click();
  await expect(dialog).toBeVisible();
  await expect(thinkingGroup.getByRole("radio", { name: "High" })).toHaveAttribute("aria-checked", "true");
  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: High");

  // Search and pick a different model for turn 1 (picking a model closes the popover).
  await dialog.getByRole("combobox", { name: "Search models" }).fill("sonnet");
  await dialog.getByRole("option", { name: /Claude Sonnet 5\.6/ }).click();
  await expect(dialog).toHaveCount(0);
  await expect(modelBtn).toHaveAccessibleName("Model: Claude Sonnet 5.6, Thinking: High");

  const sent = () => page.evaluate(() =>
    window.__navigation.calls()
      .filter(call => call.command === "send_prompt")
      .map(call => ({ thinking: call.args.thinking ?? null, model: call.args.model ?? null })),
  );
  await page.locator("#ask").fill("Turn one");
  await page.locator("#ask").press("Enter");
  await expect.poll(sent).toEqual([{ thinking: "high", model: "anthropic/claude-sonnet-5.6" }]);

  // Switch back to default model on turn 2 in the same chat.
  await modelBtn.click();
  await page.getByRole("option", { name: /Default.*GPT 6\.3 Astra/ }).click();
  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: High");
  await page.locator("#ask").fill("Turn two");
  await page.locator("#ask").press("Enter");
  await expect.poll(sent).toEqual([
    { thinking: "high", model: "anthropic/claude-sonnet-5.6" },
    { thinking: "high", model: null },
  ]);

  // Escape closes the popover without affecting the open chat.
  await modelBtn.click();
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);

  // A new chat starts back on Settings' default thinking and model.
  await page.evaluate(() => window.__navigation.open({ chat: { session: null } }));
  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: Medium (default)");
});

test("model picker left provider rail switches between ChatGPT and OpenRouter models", async ({ page }) => {
  const owner = {
    can_change: true,
    chat: { model: "openai/gpt-6.3-astra", default: "openai/gpt-6.3-astra", picked: false, thinking: "low", default_thinking: "low" },
    voice: { model: "openai/gpt-6.3-astra", default: "openai/gpt-6.3-astra", picked: false, thinking: null, default_thinking: "low" },
    background: null,
    suggested: ["openai:gpt-6.2-sol", "openai/gpt-6.3-astra"],
    jobs: [],
  };
  const choices = {
    models: [
      { id: "openai:gpt-6.2-sol", name: "ChatGPT: GPT-6.2 Sol", context_length: 272_000, input_price: null, output_price: null, images: true, audio: false, suggested: true, first_token_ms: null, reasoning: true },
      { id: "openai/gpt-6.3-astra", name: "OpenAI: GPT-6.3 Astra", context_length: 400_000, input_price: 1.25, output_price: 10, images: true, audio: false, suggested: true, first_token_ms: 400, reasoning: true },
    ],
    decision_models: [],
  };
  const provider_auth = {
    can_change: true,
    needs_setup: false,
    chatgpt_connected: true,
    chatgpt_email: "person@example.com",
    chatgpt_plan: "pro",
    chatgpt_usage_url: "https://chatgpt.com/settings/usage",
    openrouter_connected: true,
    openrouter_source: "oauth",
    embeddings_enabled: true,
  };
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    owner_models: owner,
    owner_model_choices: choices,
    provider_auth,
    open_session: [],
    session_agents: [],
    session_files: [],
    session_sources: [],
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: null } }));

  const modelBtn = page.locator("#modelAsk");
  await modelBtn.click();
  const dialog = page.getByRole("dialog", { name: "Provider, model and thinking" });
  const rail = dialog.getByRole("group", { name: "Provider" });
  await expect(rail.getByRole("button", { name: "OpenRouter" })).toHaveAttribute("aria-pressed", "true");
  await expect(dialog.getByRole("option", { name: /GPT 6\.2 Sol/ })).toHaveCount(0);

  await rail.getByRole("button", { name: "ChatGPT" }).click();
  await expect(rail.getByRole("button", { name: "ChatGPT" })).toHaveAttribute("aria-pressed", "true");
  await expect(dialog.getByRole("option", { name: /GPT 6\.2 Sol/ })).toBeVisible();
  await dialog.getByRole("option", { name: /GPT 6\.2 Sol/ }).click();
  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.2 Sol, Thinking: Low (default)");
});
