import { expect, test } from "@playwright/test";
import { captureRun, openDesktop, openSettings, pageErrors, runEvents, startReply } from "./harness.ts";

const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");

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

test("a chat's model and thinking follow it from the server, and changes go back", async ({ page }) => {
  const setting = (model: string) => ({ model, default: model, picked: false, thinking: "medium", default_thinking: "low" });
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    owner_models: { can_change: true, chat: setting("openai/gpt-6.3-astra"), voice: setting("openai/gpt-6.3-astra"), background: null, suggested: ["openai/gpt-6.3-astra", "anthropic/claude-sonnet-5.6"], jobs: [] },
    open_session: [], session_agents: [], session_files: [], session_sources: [],
    chat_pick: { model: "anthropic/claude-sonnet-5.6", thinking: "xhigh" },
  });
  const open = (session: string) => page.evaluate(id => window.__navigation.open({ chat: { session: id } }), session);
  const saved = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_chat_pick").map(call => call.args));
  const button = page.locator("#modelAsk");

  await open("picked-elsewhere");
  await expect(button).toHaveAccessibleName(/Claude Sonnet 5\.6, Thinking: Extra high/);

  // The model picker always sits on the row below the text field, so typing past it does not shift the composer or chat.
  const ask = page.locator("#ask"), prompt = page.locator(".dinput.dgrow"), body = page.locator("#body");
  const askBefore = await ask.boundingBox(), buttonBefore = await button.boundingBox(), promptBefore = await prompt.boundingBox(), bodyBefore = await body.boundingBox();
  expect(askBefore && buttonBefore && buttonBefore.y).toBeGreaterThanOrEqual((askBefore?.y ?? 0) + (askBefore?.height ?? 0));
  await ask.fill("I want a remote assistant that can connect to my phone");
  expect(await prompt.boundingBox()).toEqual(promptBefore);
  expect(await button.boundingBox()).toEqual(buttonBefore);
  expect(await body.boundingBox()).toEqual(bodyBefore);
  await ask.fill("");

  // The server does not answer: the change shows here, and goes up when the chat opens again.
  await page.evaluate(() => window.__navigation.rejectWith("set_chat_pick", "no connection"));
  await button.click();
  await page.getByRole("radio", { name: "Low", exact: true }).click();
  await page.keyboard.press("Escape");
  await expect(button).toHaveAccessibleName(/Thinking: Low/);
  const change = { id: "picked-elsewhere", pick: { model: "anthropic/claude-sonnet-5.6", thinking: "low" } };
  await expect.poll(saved).toEqual([change]);

  await page.evaluate(() => { window.__navigation.acceptAgain("set_chat_pick"); window.__navigation.respond("chat_pick", { model: null, thinking: null }); });
  await open("another-chat");
  await expect(button).toHaveAccessibleName(/\(default\), Thinking: Medium \(default\)/);
  await expect.poll(saved).toEqual([change, change]);

  // Settled, the chat takes what another device picked since.
  await open("picked-elsewhere");
  await expect(button).toHaveAccessibleName(/\(default\), Thinking: Medium \(default\)/);
  expect(await saved()).toHaveLength(2);
});

test("picks made before the server kept them go up once, unless it has some", async ({ page }) => {
  await page.addInitScript(() => {
    if (localStorage.getItem("chat.model") === null) localStorage.setItem("chat.model", JSON.stringify({ chats: { "old-chat": "vendor/old" }, fresh: null }));
  });
  await openDesktop(page, { open_session: [], session_agents: [], session_files: [], session_sources: [], chat_pick: { model: null, thinking: null } });
  const saved = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_chat_pick").map(call => call.args));
  await page.evaluate(() => window.__navigation.open({ chat: { session: "new-chat" } }));
  await expect.poll(saved).toEqual([{ id: "old-chat", pick: { model: "vendor/old", thinking: null } }]);

  // Cleared on another device since, it is not brought back.
  await page.evaluate(() => window.__navigation.open({ chat: { session: "old-chat" } }));
  await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem("chat.model")!).chats)).toEqual({});
  expect(await saved()).toHaveLength(1);
});

test("each chat keeps its own draft locally and on the server, and sending clears it", async ({ page }) => {
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    list_sessions: [
      { id: "chat-a", title: "First chat", pinned: false, updated_at: 2000, bot_id: null, archived: false, unread: false },
      { id: "chat-b", title: "Second chat", pinned: false, updated_at: 1000, bot_id: null, archived: false, unread: false },
    ],
    open_session: [], session_agents: [], session_files: [], session_sources: [],
    "chat_draft:chat-a": "From another device",
    "chat_draft:chat-b": "",
  });
  const open = (session: string | null) => page.evaluate(id => window.__navigation.open({ chat: { session: id } }), session);
  const saved = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_chat_draft").map(call => call.args));
  const ask = page.locator("#ask");

  // Opening a chat shows the draft stored for it on the server.
  await open("chat-a");
  await expect(ask).toHaveValue("From another device");

  // Typing updates the draft and flushes it immediately when switching to another chat.
  await ask.fill("Updated in chat A");
  await open("chat-b");
  await expect(ask).toHaveValue("");
  await expect.poll(saved).toEqual([{ id: "chat-a", draft: "Updated in chat A" }]);

  // Failed server saves keep the draft locally and retry on reconnect.
  await page.evaluate(() => window.__navigation.rejectWith("set_chat_draft", "no connection"));
  await ask.fill("Draft in chat B");
  await open(null);
  await expect(ask).toHaveValue("");
  await ask.fill("Fresh chat draft");

  await page.evaluate(() => {
    window.__navigation.acceptAgain("set_chat_draft");
    window.__navigation.respond("chat_draft:chat-a", "Updated in chat A");
    window.__navigation.respond("chat_draft:chat-b", "Draft in chat B");
    window.__navigation.emit("reconnected", null);
  });
  await expect.poll(saved).toEqual([
    { id: "chat-a", draft: "Updated in chat A" },
    { id: "chat-b", draft: "Draft in chat B" },
    { id: "chat-b", draft: "Draft in chat B" },
  ]);

  // Returning to each chat (and to the unsent new chat) restores its own draft.
  await open("chat-a");
  await expect(ask).toHaveValue("Updated in chat A");
  await open(null);
  await expect(ask).toHaveValue("Fresh chat draft");
  await open("chat-b");
  await expect(ask).toHaveValue("Draft in chat B");

  // Sending clears the session's draft locally and on the server.
  await page.evaluate(() => window.__navigation.hold("send_prompt"));
  await ask.press("Enter");
  await expect(ask).toHaveValue("");
  await expect.poll(async () => (await saved()).at(-1)).toEqual({ id: "chat-b", draft: "" });
});

test("composer defaults thinking to Settings without Auto and switches models across turns", { tag: "@windows" }, async ({ page }) => {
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
  await expect(dialog.getByRole("option", { name: /^GPT 6\.3 Astra \$1\.25\/M$/ })).toBeVisible();
  await expect(dialog.getByRole("option", { name: /^Claude Sonnet 5\.6 \$2\.00\/M$/ })).toBeVisible();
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

  // A level alone keeps the chat's model, on its first row; High is not Extra high.
  await modelBtn.click();
  await page.keyboard.type("high");
  await expect(dialog.getByRole("option")).toHaveText([/^Claude Sonnet 5\.6 · High/, /^Default · High/, /^GPT 6\.3 Astra · High/]);
  await dialog.getByRole("combobox", { name: "Search models" }).fill("extra high");
  await expect(dialog.getByRole("option").first()).toHaveText(/^Claude Sonnet 5\.6 · Extra high/);
  await dialog.getByRole("combobox", { name: "Search models" }).fill("medium");
  await page.keyboard.press("Enter");
  await expect(modelBtn).toHaveAccessibleName("Model: Claude Sonnet 5.6, Thinking: Medium (default)");

  // A ChatGPT plan model thinks at Low at the least and omits per-token pricing.
  await modelBtn.click();
  await dialog.getByRole("button", { name: "ChatGPT" }).click();
  const chatGptOption = dialog.getByRole("option", { name: /GPT 6\.2 Sol/ });
  await expect(chatGptOption).not.toContainText("$");
  await chatGptOption.click();
  await modelBtn.click();
  await expect(thinkingGroup.getByRole("radio")).toHaveText([/Default/, "Off", "Low", "Medium", "High", "Extra high", "Max"]);
  await page.keyboard.press("Escape");

  // A new chat starts back on Settings' default thinking and model.
  await page.evaluate(() => window.__navigation.open({ chat: { session: null } }));
  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: Medium (default)");

  // From another provider's list, a level alone still keeps the default model.
  await modelBtn.click();
  await dialog.getByRole("button", { name: "ChatGPT" }).click();
  await page.keyboard.type("high");
  await expect(dialog.getByRole("option").first()).toHaveText(/^Default · High/);
  await page.keyboard.press("Enter");
  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: High");
});

test.describe("on a phone", () => {
  test.use({ userAgent: "Mozilla/5.0 (Linux; Android 17; Phone) AppleWebKit/537.36 Chrome/145.0.0.0 Mobile Safari/537.36", viewport: { width: 390, height: 780 } });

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

});

test("@ picks people, apps, chats, routines and skills, and the message carries which", { tag: "@webkit" }, async ({ page }) => {
  const chat = (id: string, title: string, updated_at: number) => ({ id, title, pinned: false, updated_at, archived: false, unread: false });
  await openDesktop(page, {
    steer_run: "taken", open_session: [], session_agents: [], session_files: [], session_sources: [],
    get_user_profile: { people: [{ id: "person-1", name: "Ana Example", relation: "Sister" }, { id: "person-2", name: "Anton Sample", relation: "" }] },
    list_apps: [{ slug: "gmail", name: "Gmail", connected: true, logo_url: "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg'/>" }, { slug: "github", name: "GitHub", connected: false, logo_url: null }],
    list_sessions: [chat("live-chat", "Another plan", 3), chat("trip", "Trip plan", 2)],
    list_crons: [{ id: "routine-1", label: "Morning summary", schedule: "0 8 * * *" }],
    list_skills: [{ id: "skill-1", name: "Write in my voice", description: "For emails", enabled: true }],
  });
  const menu = page.getByRole("listbox", { name: "Mention" }), options = menu.getByRole("option"), ask = page.locator("#ask");
  const sent = (command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => [call.args.message, call.args.mentions]), command);

  // In a new chat the menu fits in the window.
  await ask.pressSequentially("Hi @");
  await expect(options).toHaveCount(7);
  await expect(menu.getByRole("option", { name: "Gmail" }).locator("img.mlogo")).toBeVisible();
  const box = (await menu.boundingBox())!;
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(box.y + box.height).toBeLessThanOrEqual(900);
  await ask.pressSequentially("gm");
  await ask.press("Tab");
  // Send with the menu open sends what is typed, and closes it.
  await ask.pressSequentially("and @an");
  await expect(menu).toBeVisible();
  await page.locator("#sendAsk").click();
  await expect(menu).toHaveCount(0);
  await expect.poll(() => sent("send_prompt")).toEqual([["Hi @Gmail and @an", [{ kind: "app", id: "gmail", name: "Gmail" }]]]);
  // The sent message bubble keeps the picked mention as a clickable reference.
  await expect(page.locator(".dcoderen.user .dmention-ref")).toHaveText(["@Gmail"]);

  const reply = await startReply(page, "Hello");
  await reply({ kind: "started", run_id: "run-1", session_id: "live-chat" });

  // Not in an address, and Escape closes only the menu.
  await ask.pressSequentially("me@an");
  await expect(menu).toHaveCount(0);
  await ask.fill("");
  await ask.pressSequentially("Ask @");
  await expect(menu).toBeVisible();
  await ask.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(ask).toHaveValue("Ask @");
  await expect(ask).toBeFocused();

  // Return picks what is lit and does not send. The open chat is not listed.
  await ask.fill("");
  await ask.pressSequentially("Ask @an");
  await expect(options).toHaveText([/Ana Example/, /Anton Sample/]);
  await ask.press("ArrowDown");
  await ask.press("ArrowUp");
  await ask.press("Enter");
  await expect(ask).toHaveValue("Ask @Ana Example ");
  await expect(menu).toHaveCount(0);
  // A picked mention is highlighted and removed whole on Backspace.
  await expect(page.locator(".cx-layer .cx-mention")).toHaveText(["@Ana Example"]);
  await ask.press("Backspace");
  await expect(ask).toHaveValue("Ask @Ana Example");
  await ask.press("Backspace");
  await expect(ask).toHaveValue("Ask ");
  await expect(page.locator(".cx-layer .cx-mention")).toHaveCount(0);
  await ask.pressSequentially("@an");
  await ask.press("Enter");
  await expect(ask).toHaveValue("Ask @Ana Example ");
  await ask.pressSequentially("about @trip p");
  await options.first().click();
  await expect(ask).toHaveValue("Ask @Ana Example about @Trip plan ");
  await expect(page.locator(".cx-layer .cx-mention")).toHaveText(["@Ana Example", "@Trip plan"]);
  expect(await sent("steer_run")).toEqual([]);

  const mentions = [{ kind: "person", id: "person-1", name: "Ana Example" }, { kind: "chat", id: "trip", name: "Trip plan" }], message = "Ask @Ana Example about @Trip plan";
  await ask.press("Enter");
  await expect.poll(() => sent("steer_run")).toEqual([[message, mentions]]);
  await expect(page.locator(".dcoderen.user .dmention-ref").filter({ hasText: "@Trip plan" })).toBeVisible();
  await page.locator(".dcoderen.user .dmention-ref", { hasText: "@Trip plan" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").map(call => call.args.id))).toContain("trip");

  // The next message can start with a pick too.
  for (let picked = 0; picked < 2; picked++) {
    await ask.pressSequentially("@ana");
    await expect(menu).toBeVisible();
    await ask.press("Tab");
    await ask.press("Enter");
    await expect(ask).toHaveValue("");
  }
});

test("memory preview waits 400 ms after the last edit", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [], preview_memories: ["Likes quiet cafes", "Avoids dairy", "Prefers tea", "Enjoys reading"],
    list_memories: ["Likes quiet cafes", "Avoids dairy"].map((content, index) => ({ id: String(index), content, category: "General", source: "user", updated: "2026-01-01" })),
    list_memory_reads: [], list_memory_scopes: [], list_memory_history: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "example" } }));
  const ask = page.locator("#ask");
  await expect(ask).toBeVisible();
  await page.clock.install({ time: new Date(2026, 0, 1) });
  await page.clock.pauseAt(new Date(2026, 0, 1, 0, 1));
  const calls = () => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "preview_memories").map(c => c.args));
  await ask.fill("private draft");
  await page.clock.fastForward(500);
  expect(await calls()).toEqual([]);
  await page.evaluate(() => {
    localStorage.setItem("memory-preview", "on");
    window.dispatchEvent(new Event("memory-preview"));
  });
  await ask.fill("Find a");
  await page.clock.fastForward(300);
  await ask.fill("Find a cafe");
  await page.clock.fastForward(399);
  expect(await calls()).toEqual([]);
  await page.clock.fastForward(1);
  await expect(page.getByText("Likes quiet cafes")).toBeVisible();
  const preview = page.getByRole("group", { name: "Related memories" });
  await expect(preview.getByText("Related memories")).toHaveCount(0);
  await expect(preview.getByRole("button")).toHaveCount(3);
  const attach = page.locator("#ask").locator("..").locator(".dattach");
  expect(await attach.evaluate(el => el.getBoundingClientRect().top)).toBeGreaterThanOrEqual(await preview.evaluate(el => el.getBoundingClientRect().bottom));
  await preview.getByText("+2").click();
  await expect(preview.getByText("Prefers tea")).toBeVisible();
  expect(await calls()).toEqual([{ draft: "Find a cafe" }]);
  await ask.fill("");
  await expect(page.getByText("Likes quiet cafes")).toHaveCount(0);
  await ask.fill("Find a cafe");
  await page.clock.fastForward(400);
  await preview.getByText("Avoids dairy").click();
  await expect(page.getByRole("option", { selected: true })).toContainText("Avoids dairy");
});

test("recall sensitivity setting updates server preference and refreshes draft previews", async ({ page }) => {
  await openDesktop(page, {
    settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false },
    list_devices: { devices: [], server: "answered" },
    open_session: [], session_agents: [], session_files: [], session_sources: [],
    preview_memories: ["Likes quiet cafes"],
    recall_sensitivity: "balanced",
    set_recall_sensitivity: "strict",
  });
  await page.clock.install({ time: new Date(2026, 0, 1) });
  await page.clock.pauseAt(new Date(2026, 0, 1, 0, 1));
  await page.evaluate(() => {
    localStorage.setItem("memory-preview", "on");
    window.dispatchEvent(new Event("memory-preview"));
    window.__navigation.open({ chat: { session: "example" } });
  });
  const ask = page.locator("#ask");
  await expect(ask).toBeVisible();
  await ask.fill("Find a cafe");
  await page.clock.fastForward(400);
  await expect(page.getByRole("group", { name: "Related memories" }).getByText("Likes quiet cafes")).toBeVisible();

  const sheet = await openSettings(page);
  const group = sheet.getByRole("radiogroup", { name: "Recall sensitivity" });
  await expect(group.getByRole("radio", { name: "Balanced" })).toHaveAttribute("aria-checked", "true");
  await group.getByRole("radio", { name: "Strict" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "set_recall_sensitivity").map(c => c.args))).toEqual([{ sensitivity: "strict" }]);
  await expect(group.getByRole("radio", { name: "Strict" })).toHaveAttribute("aria-checked", "true");

  await page.evaluate(() => {
    window.__navigation.respond("set_recall_sensitivity", "off");
    window.__navigation.respond("preview_memories", []);
  });
  await group.getByRole("radio", { name: "Off" }).click();
  await expect(group.getByRole("radio", { name: "Off" })).toHaveAttribute("aria-checked", "true");
  await expect(page.getByRole("group", { name: "Related memories" })).toHaveCount(0);
});

test("composer selects video models across providers for text-to-video and attached images, keeps approval, and clears back to normal chat", async ({ page }) => {
  const errors = pageErrors(page);
  const owner = {
    can_change: true,
    chat: { model: "openai/gpt-6.3-astra", default: "openai/gpt-6.3-astra", picked: false, thinking: "medium", default_thinking: "low" },
    voice: { model: "openai/gpt-6.3-astra", default: "openai/gpt-6.3-astra", picked: false, thinking: null, default_thinking: "low" },
    background: null,
    suggested: ["openai/gpt-6.3-astra", "anthropic/claude-sonnet-5.6"],
    jobs: [],
  };
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    owner_models: owner,
    owner_model_choices: {
      models: [{ id: "venice:quiet-model", name: "Venice: Quiet Model", context_length: 65536, input_price: 0.1, output_price: 0.4, images: false, audio: false, suggested: false, first_token_ms: null, reasoning: false }],
      decision_models: [],
      media_prices: [
        { id: "openrouter:google/veo-3.1-fast", usd: 0.1, unit: "second" },
        { id: "fal:fal-ai/veo3.1/lite", usd: 0.05, unit: "second" },
      ],
      media_models: [
        { id: "kling:kling-4.5-preview", label: "Kling 4.5 Preview", service: "Kling", kind: "video", created: 2 },
        { id: "kling:kling-4.0", label: "Kling 4.0", service: "Kling", kind: "video", created: 1, from_image_id: "kling:kling-4.0", reference_id: "kling:kling-4.0", max_images: 7 },
        { id: "kling:kling-4.0", label: "Kling 4.0", service: "Kling", kind: "image", created: 1 },
        { id: "fal:fal-ai/veo3.1/lite", label: "Veo 3.1 Lite", service: "fal", kind: "video", from_image_id: "fal:fal-ai/veo3.1/lite/image-to-video", max_images: 1, uses_first_frame: true },
        { id: "fal:fal-ai/kling-video/o3/pro/text-to-video", label: "Kling O3 Pro", service: "fal", kind: "video", from_image_id: "fal:fal-ai/kling-video/o3/pro/image-to-video", reference_id: "fal:fal-ai/kling-video/o3/pro/reference-to-video", max_images: 4, uses_first_frame: true },
        { id: "fal:meta/muse-image-2", label: "Muse Image 2", service: "fal", kind: "image", created: 1 },
        { id: "openrouter:meta/muse-image-2", label: "Muse Image 2", service: "OpenRouter", kind: "image", created: 1 },
      ],
    },
    provider_auth: {
      can_change: true,
      needs_setup: false,
      chatgpt_connected: false,
      chatgpt_email: null,
      chatgpt_plan: null,
      chatgpt_usage_url: "https://chatgpt.com/settings/usage",
      openrouter_connected: true,
      openrouter_source: "config",
      embeddings_enabled: true,
      openrouter_chat: true,
      direct_chat: ["mistral", "venice"],
    },
    server_keys: {
      can_change: true,
      can_use_kling: true,
      keys: [
        { service: "fal", configured: true, source: "saved", last4: "1234" },
        { service: "venice", configured: true, source: "saved", last4: "5678" },
        { service: "kling", configured: true, source: "saved", last4: "9876" },
      ],
    },
    send_prompt: { at: 1 },
    open_session: [],
    session_agents: [],
    session_files: [],
    session_sources: [],
    list_apps: [],
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "kling-chat" } }));

  const ask = page.locator("#ask");
  const modelBtn = page.locator("#modelAsk");
  const sent = () => page.evaluate(() =>
    window.__navigation.calls()
      .filter(call => call.command === "send_prompt")
      .map(call => ({
        message: String(call.args.message),
        images: Array.isArray(call.args.images) ? call.args.images.length : 0,
        model: call.args.model ?? null,
        thinking: call.args.thinking ?? null,
      })),
  );

  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: Medium (default)");

  // Select Kling 4.0 from the unified Video rail tab (with divider separating chat providers from media modes).
  await modelBtn.click();
  const dialog = page.getByRole("dialog", { name: "Provider, model and thinking" });
  await expect(dialog.locator(".dmodel-rail .dmodel-sep")).toHaveCount(1);
  await expect(dialog.getByRole("button", { name: "Kling" })).toHaveCount(0);
  await expect(dialog.getByRole("button", { name: "Mistral", exact: true })).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Z.ai", exact: true })).toHaveCount(0);
  await dialog.getByRole("button", { name: "Venice", exact: true }).click();
  await expect(dialog.getByRole("option", { name: /Quiet Model/ })).toBeVisible();
  await dialog.getByRole("button", { name: "Video" }).click();
  await expect(dialog.getByRole("radiogroup", { name: "Thinking" })).toHaveCount(0);
  await expect(dialog.getByRole("option", { name: /Veo 3\.1 Fast.*OpenRouter/ })).toContainText("$0.10/s · OpenRouter");
  await expect(dialog.getByRole("option", { name: /Veo 3\.1 Lite.*fal/ })).toContainText("$0.05/s · fal");
  await expect(dialog.getByRole("option", { name: /Wan 3\.0.*Venice/ })).toBeVisible();
  // A row says when its model takes reference pictures.
  await expect(dialog.getByRole("option", { name: /Kling O3 Pro/ })).toContainText("fal · refs");
  await expect(dialog.getByRole("option", { name: /Veo 3\.1 Lite.*fal/ })).not.toContainText("refs");
  await dialog.getByRole("option", { name: /^Kling 4\.0 Kling · refs$/ }).click();

  await expect(modelBtn).toHaveAccessibleName("Video model: Kling 4.0");
  await expect(page.locator("#clearVideoAsk")).toBeVisible();
  await expect(ask).toHaveAttribute("placeholder", "Describe the video to make with Kling 4.0…");

  // 1. Text-only Kling video request: reaches video_gen with kling:kling-4.0, keeps chat model, and hides tool syntax while preserving user text.
  await ask.fill("A paper lantern drifting down a quiet river at dusk");
  await ask.press("Enter");
  await expect.poll(() => sent().then(list => list.length)).toBe(1);
  expect((await sent())[0]).toEqual({
    message: "A paper lantern drifting down a quiet river at dusk\n\n[Thingy video: use video_gen with model kling:kling-4.0]",
    images: 0,
    model: null,
    thinking: null,
  });
  await expect(page.locator(".dcoderen.user .said").first()).toHaveText("A paper lantern drifting down a quiet river at dusk");

  // 2. Attached reference images with Kling 4.0: sends 1-based references and both attached JPEGs without exposing tool syntax.
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Attach" }).click();
  await page.getByRole("menuitem", { name: "Files…" }).click();
  await (await chooser).setFiles([
    { name: "tower.png", mimeType: "image/png", buffer: PNG },
    { name: "bird.png", mimeType: "image/png", buffer: PNG },
  ]);
  await expect(page.locator(".dthumb")).toHaveCount(2);
  await expect(ask).toHaveAttribute("placeholder", "Describe the video using these reference images…");

  await ask.fill("The bird circles the tower");
  await ask.press("Enter");
  await expect.poll(() => sent().then(list => list.length)).toBe(2);
  expect((await sent())[1]).toEqual({
    message: 'The bird circles the tower\n\n[Thingy video: use video_gen with model kling:kling-4.0 and references [{"attached":1},{"attached":2}]]',
    images: 2,
    model: null,
    thinking: null,
  });
  await expect(page.locator(".dcoderen.user .said").nth(1)).toHaveText("The bird circles the tower");

  // 3. Switching to fal Veo 3.1 Lite enforces 1 starting image and uses the image-to-video slug with first_frame.
  await modelBtn.click();
  await dialog.getByRole("option", { name: /Veo 3\.1 Lite.*fal/ }).click();
  await expect(modelBtn).toHaveAccessibleName("Video model: Veo 3.1 Lite");
  const chooserTwo = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Attach" }).click();
  await page.getByRole("menuitem", { name: "Files…" }).click();
  await (await chooserTwo).setFiles([
    { name: "a.png", mimeType: "image/png", buffer: PNG },
    { name: "b.png", mimeType: "image/png", buffer: PNG },
  ]);
  await ask.fill("Pan across the valley");
  await ask.press("Enter");
  await expect(page.locator(".derr")).toHaveText("Veo 3.1 Lite takes up to 1 reference image in one message");
  await page.getByRole("button", { name: "Remove image 2" }).click();
  await ask.press("Enter");
  await expect.poll(() => sent().then(list => list.length)).toBe(3);
  expect((await sent())[2]).toEqual({
    message: 'Pan across the valley\n\n[Thingy video: use video_gen with model fal:fal-ai/veo3.1/lite/image-to-video and first_frame {"attached":1}]',
    images: 1,
    model: null,
    thinking: null,
  });
  await expect(page.locator(".dcoderen.user .said").nth(2)).toHaveText("Pan across the valley");

  // A model picked with @ goes with the message as a mention, and the composer's sticky pick
  // adds no directive of its own.
  await ask.fill("");
  // One that makes both pictures and video is listed once.
  await ask.pressSequentially("@kling 4.0");
  const models = page.getByRole("listbox", { name: "Mention" }).getByRole("option");
  await expect(models).toHaveCount(1);
  await expect(models).toHaveAccessibleName("Kling 4.0 Kling, image and video, refs");
  await expect(models.locator(".dvendor")).toHaveAttribute("data-logo", "kling");
  // A model shows its maker's logo, whichever service runs it.
  await ask.fill("");
  await ask.pressSequentially("@muse");
  await expect(models).toHaveCount(2);
  for (const model of await models.all()) await expect(model.locator(".dvendor")).toHaveAttribute("data-logo", "meta");
  await ask.fill("");
  await ask.pressSequentially("Waves with @kling 4.5");
  const option = page.getByRole("listbox", { name: "Mention" }).getByRole("option", { name: "Kling 4.5 Preview Kling, video" });
  await expect(option).toBeVisible();
  await ask.press("Tab");
  await ask.press("Enter");
  await expect.poll(() => sent().then(list => list.length)).toBe(4);
  expect((await sent())[3].message).toBe("Waves with @Kling 4.5 Preview");
  expect(await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").at(-1)?.args.mentions))
    .toEqual([{ kind: "model", id: "kling:kling-4.5-preview", name: "Kling 4.5 Preview" }]);

  // 4. Clearing video returns the composer to normal chat and preserves plain messages.
  await page.locator("#clearVideoAsk").click();
  await expect(page.locator("#clearVideoAsk")).toHaveCount(0);
  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: Medium (default)");
  await expect(ask).toHaveAttribute("placeholder", "Ask a follow-up…");

  await ask.fill("Thanks, summarize our two ideas");
  await ask.press("Enter");
  await expect.poll(() => sent().then(list => list.length)).toBe(5);
  expect((await sent())[4]).toEqual({
    message: "Thanks, summarize our two ideas",
    images: 0,
    model: null,
    thinking: null,
  });

  // Several pictures go to the model's reference endpoint, under its one row.
  await modelBtn.click();
  await dialog.getByRole("button", { name: "Video" }).click();
  await dialog.getByRole("option", { name: /Kling O3 Pro/ }).click();
  const references = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Attach", exact: true }).click();
  await page.getByRole("menuitem", { name: "Files…" }).click();
  await (await references).setFiles([
    { name: "tower.png", mimeType: "image/png", buffer: PNG },
    { name: "bird.png", mimeType: "image/png", buffer: PNG },
  ]);
  await ask.fill("The bird lands");
  await ask.press("Enter");
  await expect.poll(() => sent().then(list => list.at(-1)?.message)).toBe(
    'The bird lands\n\n[Thingy video: use video_gen with model fal:fal-ai/kling-video/o3/pro/reference-to-video and references [{"attached":1},{"attached":2}]]',
  );
  await page.locator("#clearVideoAsk").click();

  // 5. Re-selecting Kling 4.0 keeps the existing video_gen approval card flow.
  await modelBtn.click();
  await dialog.getByRole("button", { name: "Video" }).click();
  await dialog.getByRole("option", { name: /^Kling 4\.0 Kling · refs$/ }).click();
  await captureRun(page);
  await ask.fill("Waves breaking over basalt cliffs");
  await ask.press("Enter");
  const reply = await runEvents(page);
  await reply({ kind: "started", run_id: "run-video-approval", session_id: "kling-chat" });
  await reply({
    kind: "approval",
    query_id: "video-call-1",
    app: "Video",
    action: "make a video",
    fields: [
      { label: "Video", value: "Waves breaking over basalt cliffs", item: null, email: null },
      { label: "Model", value: "kling-4.0 on Kling", item: null, email: null },
      { label: "Length", value: "5 seconds", item: null, email: null },
    ],
    arguments: JSON.stringify({ model: "kling:kling-4.0", prompt: "Waves breaking over basalt cliffs", seconds: 5 }),
  });
  const card = page.locator(".dinput .dcard");
  await expect(card).toContainText("make a video?");
  await expect(card).toContainText("kling-4.0 on Kling");
  await card.getByRole("button", { name: "Deny", exact: true }).click();
  await expect(card).toHaveCount(0);

  // 6. A video being made shows as a card, and the made one keeps what it took.
  const call = { call_id: "video-call-2", name: "video_gen" };
  const args = JSON.stringify({ name: "Lantern river", prompt: "A paper lantern on a river", seconds: 5, resolution: "1080p", aspect_ratio: "16:9" });
  await reply({ kind: "tool_started", ...call, description: "Making a video…", parent: null });
  await reply({ kind: "tool_arguments", call_id: call.call_id, arguments: args });
  const making = page.getByRole("group", { name: "Lantern river" });
  await expect(making.getByRole("status")).toContainText("Making your video");
  await expect(making).toContainText("5 s · 1080p · 16:9");
  await reply({
    kind: "tool_result", ...call, success: true, choice: null, agent: null,
    output: JSON.stringify({ model: "kling:kling-4.0", estimated_cost_usd: "0.42", total_tokens: 1200 }),
    file: { id: "video-1", name: "lantern.mp4", mime: "video/mp4", size: 900, opens: false },
    images: [], products: null, cards: null, chart: null, map: null, trip: null,
  });
  await expect(making).toHaveCount(0);
  const made = page.getByRole("group", { name: "lantern.mp4" });
  await expect(made).toContainText("kling:kling-4.0 · 5 s · 1080p · 16:9 · about $0.42 · 1,200 tok");
  await made.getByText("Prompt", { exact: true }).click();
  await expect(made).toContainText("A paper lantern on a river");
  expect(errors).toEqual([]);
});

test("member composer enables Video only when shared media allows can_use_kling", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    owner_models: null,
    provider_auth: {
      can_change: false,
      needs_setup: false,
      chatgpt_connected: false,
      chatgpt_email: null,
      chatgpt_plan: null,
      chatgpt_usage_url: "https://chatgpt.com/settings/usage",
      openrouter_connected: true,
      openrouter_source: "config",
      embeddings_enabled: true,
      openrouter_chat: true,
    },
    server_keys: { can_change: false, can_use_kling: false, keys: [] },
    open_session: [],
    session_agents: [],
    session_files: [],
    session_sources: [],
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "member-chat" } }));
  await expect(page.locator("#modelAsk")).toHaveCount(0);

  await page.evaluate(() => {
    window.__navigation.respond("server_keys", { can_change: false, can_use_kling: true, keys: [] });
    window.__navigation.emit("link-state", "linked");
  });
  await expect(page.locator("#modelAsk")).toBeVisible();
  await page.locator("#modelAsk").click();
  const dialog = page.getByRole("dialog", { name: "Provider, model and thinking" });
  await expect(dialog.getByRole("button", { name: "Images" })).toBeEnabled();
  await expect(dialog.getByRole("button", { name: "Video" })).toBeEnabled();
  await dialog.getByRole("button", { name: "Video" }).click();
  await expect(dialog.getByRole("option", { name: /^Kling 4\.0 Kling$/ })).toBeVisible();
  await expect(dialog.getByRole("option", { name: /OpenRouter/ })).toHaveCount(0);

  // A member's own Grok plan draws pictures with no key, once it is connected.
  const grok = dialog.getByRole("option", { name: /Grok Imagine 2\.0/ });
  await dialog.getByRole("button", { name: "Images" }).click();
  await expect(grok).toHaveCount(0);
  await page.evaluate(() => {
    window.__navigation.respond("provider_auth", {
      can_change: false,
      needs_setup: false,
      chatgpt_connected: false,
      chatgpt_email: null,
      chatgpt_plan: null,
      chatgpt_usage_url: "https://chatgpt.com/settings/usage",
      openrouter_connected: true,
      openrouter_source: "config",
      embeddings_enabled: true,
      openrouter_chat: true,
      grok_connected: true,
    });
    window.__navigation.emit("link-state", "linked");
  });
  await expect(grok).toBeVisible();
  expect(errors).toEqual([]);
});

test("composer selects image models for text-to-image and reference edits, enforces limits, and clears to normal chat", async ({ page }) => {
  const errors = pageErrors(page);
  const owner = {
    can_change: true,
    chat: { model: "openai/gpt-6.3-astra", default: "openai/gpt-6.3-astra", picked: false, thinking: "medium", default_thinking: "low" },
    voice: { model: "openai/gpt-6.3-astra", default: "openai/gpt-6.3-astra", picked: false, thinking: null, default_thinking: "low" },
    background: null,
    suggested: ["openai/gpt-6.3-astra", "anthropic/claude-sonnet-5.6"],
    jobs: [],
  };
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    owner_models: owner,
    owner_model_choices: {
      models: [],
      decision_models: [],
      media_prices: [
        { id: "openrouter:qwen/qwen-image-3", usd: 0.03, unit: "image" },
        { id: "fal:fal-ai/flux-2", usd: 0.012, unit: "megapixel" },
      ],
    },
    provider_auth: {
      can_change: true,
      needs_setup: false,
      chatgpt_connected: false,
      chatgpt_email: null,
      chatgpt_plan: null,
      chatgpt_usage_url: "https://chatgpt.com/settings/usage",
      openrouter_connected: true,
      openrouter_source: "config",
      embeddings_enabled: true,
      openrouter_chat: true,
    },
    server_keys: {
      can_change: true,
      can_use_kling: true,
      keys: [
        { service: "fal", configured: true, source: "saved", last4: "1234" },
        { service: "kling", configured: true, source: "saved", last4: "9876" },
      ],
    },
    send_prompt: { at: 1 },
    open_session: [],
    session_agents: [],
    session_files: [],
    session_sources: [],
    list_apps: [],
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "image-chat" } }));

  const ask = page.locator("#ask");
  const modelBtn = page.locator("#modelAsk");
  const sent = () => page.evaluate(() =>
    window.__navigation.calls()
      .filter(call => call.command === "send_prompt")
      .map(call => ({
        message: String(call.args.message),
        images: Array.isArray(call.args.images) ? call.args.images.length : 0,
        model: call.args.model ?? null,
        thinking: call.args.thinking ?? null,
      })),
  );

  // Pick Nano Banana 3 from the Images tab.
  await modelBtn.click();
  const dialog = page.getByRole("dialog", { name: "Provider, model and thinking" });
  await dialog.getByRole("button", { name: "Images" }).click();
  await expect(dialog.getByRole("radiogroup", { name: "Thinking" })).toHaveCount(0);
  await expect(dialog.getByRole("option", { name: /^Qwen-Image-3 \$0\.03 · OpenRouter · refs$/ })).toBeVisible();
  await expect(dialog.getByRole("option", { name: /^FLUX\.2 \$0\.012\/MP · fal · refs$/ })).toBeVisible();
  await expect(dialog.getByRole("option", { name: /Kling 4\.0/ })).toBeVisible();
  await dialog.getByRole("option", { name: /Nano Banana 3/ }).click();

  await expect(modelBtn).toHaveAccessibleName("Image model: Nano Banana 3");
  await expect(page.locator("#clearImageAsk")).toBeVisible();
  await expect(ask).toHaveAttribute("placeholder", "Describe the image to make with Nano Banana 3…");

  // 1. Text-to-image sends image_gen directive without changing the chat LLM or exposing tool syntax in the bubble.
  await ask.fill("A ceramic teapot on a mossy stone table");
  await ask.press("Enter");
  await expect.poll(() => sent().then(list => list.length)).toBe(1);
  expect((await sent())[0]).toEqual({
    message: "A ceramic teapot on a mossy stone table\n\n[Thingy image: use image_gen with model openrouter:google/gemini-nano-banana-3]",
    images: 0,
    model: null,
    thinking: null,
  });
  await expect(page.locator(".dcoderen.user .said").first()).toHaveText("A ceramic teapot on a mossy stone table");

  // 2. Switch to FLUX.2 (fal): attached pictures use the edit slug and reject > 4 reference images visibly.
  await modelBtn.click();
  await dialog.getByRole("option", { name: /FLUX\.2/ }).click();
  await expect(modelBtn).toHaveAccessibleName("Image model: FLUX.2");

  const chooserFive = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Attach" }).click();
  await page.getByRole("menuitem", { name: "Files…" }).click();
  await (await chooserFive).setFiles([
    { name: "1.png", mimeType: "image/png", buffer: PNG },
    { name: "2.png", mimeType: "image/png", buffer: PNG },
    { name: "3.png", mimeType: "image/png", buffer: PNG },
    { name: "4.png", mimeType: "image/png", buffer: PNG },
    { name: "5.png", mimeType: "image/png", buffer: PNG },
  ]);
  await expect(page.locator(".dthumb")).toHaveCount(5);
  await ask.fill("Combine these sketches");
  await ask.press("Enter");
  await expect(page.locator(".derr")).toHaveText("Image generation takes up to 4 reference images in one message");
  expect((await sent()).length).toBe(1);

  for (let remove = 0; remove < 4; remove++) {
    await page.getByRole("button", { name: "Remove image 2" }).click();
  }
  await expect(page.locator(".dthumb")).toHaveCount(1);
  await expect(ask).toHaveAttribute("placeholder", "Describe the image using this reference image…");

  await ask.fill("Turn this sketch into watercolor");
  await ask.press("Enter");
  await expect.poll(() => sent().then(list => list.length)).toBe(2);
  expect((await sent())[1]).toEqual({
    message: 'Turn this sketch into watercolor\n\n[Thingy image: use image_gen with model fal:fal-ai/flux-2/edit and images [{"attached":1}]]',
    images: 1,
    model: null,
    thinking: null,
  });
  await expect(page.locator(".dcoderen.user .said").nth(1)).toHaveText("Turn this sketch into watercolor");

  // 3. Clearing returns to normal chat.
  await page.locator("#clearImageAsk").click();
  await expect(page.locator("#clearImageAsk")).toHaveCount(0);
  await expect(modelBtn).toHaveAccessibleName("Model: GPT 6.3 Astra (default), Thinking: Medium (default)");
  await ask.fill("List three titles for that painting");
  await ask.press("Enter");
  await expect.poll(() => sent().then(list => list.length)).toBe(3);
  expect((await sent())[2]).toEqual({
    message: "List three titles for that painting",
    images: 0,
    model: null,
    thinking: null,
  });
  expect(errors).toEqual([]);
});
