import { expect, test } from "@playwright/test";
import { openDesktop, startReply } from "./harness.ts";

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
