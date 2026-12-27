import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

test("reply files stay mounted during refresh and open in the side panel", async ({ page }) => {
  const history = [{ role: "user", text: "Make a file", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "tool", name: "send_file", label: "Send file", success: true, route: null, file: { id: "result-1", name: "result.txt", mime: "text/plain", size: 6 }, images: [], products: null, cards: null, chart: null }, { kind: "text", html: "<p>Done.</p>" }], replies: [], model: "" }];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [], file_data: "SGVsbG8K" });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const card = page.locator(".dfile");
  await expect(card).toContainText("result.txt");
  await card.focus();
  await card.evaluate(el => Reflect.set(window, "replyFile", el));
  await page.evaluate(() => window.__navigation.emit("sessions-changed", "chat-example"));
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").length)).toBeGreaterThan(1);
  expect(await card.evaluate(el => el === Reflect.get(window, "replyFile") && document.activeElement === el)).toBe(true);
  await card.click();
  const panel = page.locator("#side-panel");
  await expect(panel.locator("pre")).toHaveText("Hello");
  await panel.getByRole("button", { name: "Open in another app" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "open_file" && call.args.id === "result-1"))).toBe(true);
  await page.getByRole("button", { name: "Save result.txt" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "save_file" && call.args.id === "result-1"))).toBe(true);
});

test("reply pictures open in the side panel after a history refresh", async ({ page }) => {
  const image = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIHWP4z8DwHwAFgAI/ScLttAAAAABJRU5ErkJggg==";
  const history = [{ role: "user", text: "Show an image", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "tool", name: "send_image", label: "Show image", success: true, route: null, file: null, images: [{ url: image, caption: "Example" }, { url: image, caption: "Second" }], products: null, cards: null, chart: null }, { kind: "text", html: "<p>Here.</p>" }], replies: [], model: "" }];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const picture = page.locator(".drpics button.pic").first();
  await expect(picture).toBeVisible();
  await expect(page.locator(".drpic").first()).not.toHaveClass(/wait/);
  await picture.focus();
  await picture.evaluate(el => Reflect.set(window, "replyPicture", el));
  await page.evaluate(() => window.__navigation.emit("sessions-changed", "chat-example"));
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").length)).toBeGreaterThan(1);
  expect(await picture.evaluate(el => el === Reflect.get(window, "replyPicture") && document.activeElement === el)).toBe(true);
  await picture.click();
  const panel = page.locator("#side-panel"), close = panel.getByRole("button", { name: "Close" });
  await expect(panel).toContainText("Example");
  await expect(panel).toContainText("1 of 2");
  await expect(close).toBeFocused();
  await close.press("ArrowRight");
  await expect(panel).toContainText("Second");
  await expect(panel.getByRole("button", { name: "Next" })).toBeDisabled();
  await close.press("Escape");
  await expect(panel).toHaveCount(0);
  await expect(picture).toBeFocused();
});

test("live chat notices show errors and retain the retry action", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "noticeEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(command, args);
    };
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  await page.locator("#ask").fill("Try this");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "noticeEvent"))).toBe("function");
  await page.evaluate(() => { const send = Reflect.get(window, "noticeEvent"); send({ kind: "error", message: "Example failure" }); send({ kind: "finished", status: "cancelled" }); });
  await expect(page.locator(".derrcard")).toContainText("Example failure");
  const retry = page.locator(".dstopped").getByRole("button", { name: "Retry" });
  await expect(retry).toBeVisible();
  await retry.click();
  await expect(page.locator(".dstopped")).toHaveCount(0);
});

test("live approval shows its answer after the card is removed", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "approvalEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(command, args);
    };
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  await page.locator("#ask").fill("Do this");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "approvalEvent"))).toBe("function");
  await page.evaluate(() => Reflect.get(window, "approvalEvent")({ kind: "approval", query_id: "query-1", app: "Example", action: "Update", fields: [] }));
  await page.locator(".dcard").getByRole("button", { name: /^Allow in this chat/ }).click();
  await expect(page.locator(".turn .dmuted")).toContainText("Allowed for the rest of this chat");
  await expect(page.locator(".dcard")).toHaveCount(0);
});

test("the live line says when the chat is summarized and when the server is out of reach", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "runEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(command, args);
    };
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  await page.locator("#ask").fill("Plan my week");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "runEvent"))).toBe("function");
  const line = page.locator(".dlive .lb");
  const send = (event: unknown) => page.evaluate(event => Reflect.get(window, "runEvent")(event), event);
  await expect(line).toHaveText("Thinking");

  await send({ kind: "compacting" });
  await expect(line).toHaveText("Compacting the chat");
  await send({ kind: "connection", reach: "lost" });
  await expect(line).toHaveText("Can't reach Thingy's server, retrying");
  await send({ kind: "connection", reach: "back" });
  await expect(line).toHaveText("Compacting the chat");
  await send({ kind: "compacted" });
  await expect(line).toHaveText("Thinking");

  // Out of reach after the reply began writing still says so.
  await send({ kind: "text", segment: 0, html: "<p>Monday</p>" });
  await expect(page.locator(".dlive")).toHaveCount(0);
  await send({ kind: "connection", reach: "lost" });
  await expect(line).toHaveText("Can't reach Thingy's server, retrying");
  await send({ kind: "text", segment: 0, html: "<p>Monday is free.</p>" });
  await expect(page.locator(".dlive")).toHaveCount(0);
});

test("a step opens to what it was called with and what it returned", async ({ page }) => {
  const output = JSON.stringify({ results: Array.from({ length: 80 }, (_, i) => ({ title: `Result ${i}`, url: `https://example.com/${i}` })) });
  const step = (query: string) => ({ kind: "tool", name: "web_search", label: null, success: true, route: null, file: null, images: [], products: null, cards: null, chart: null, agent: null, output, arguments: JSON.stringify({ query }) });
  const history = [{ role: "user", text: "Find tea", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [step("green tea"), step("oolong"), { kind: "text", html: "<p>Done.</p>" }], replies: [], model: "", cut_short: false }];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await page.locator("#body .tools .hd[data-turn]").click();

  const group = page.locator("#body .dtrun");
  await expect(group).toContainText("Searched the web ×2");
  await group.locator("> button").click();
  const row = group.locator(".dcoderen.tool.row").first();
  await expect(row).toContainText("Searched");
  await expect(row).toContainText("“green tea”");

  await row.focus();
  await row.press("Enter");
  await expect(row).toHaveAttribute("aria-expanded", "true");
  const details = page.locator(".dstepd");
  await expect(details).toHaveCount(1);
  await expect(details.locator("dl")).toContainText("query");
  await expect(details.locator("dl")).toContainText("green tea");
  await expect(details.locator("pre")).toContainText("Result 0");
  await expect(details.locator("pre")).not.toContainText("Result 79");
  await details.getByRole("button", { name: "Show more" }).click();
  await expect(details.locator("pre")).toContainText("Result 40");

  await row.press("Enter");
  await expect(details).toHaveCount(0);
  expect(pageErrors(page)).toEqual([]);
});

test("a saved turn a restart cut off says so under it, with Retry", async ({ page }) => {
  const step = { kind: "tool", name: "web_search", label: null, success: true, route: null, file: null, images: [], products: null, cards: null, chart: null, agent: null, output: "[]", arguments: null };
  const history = [{ role: "user", text: "Find tea", html: "<p>Find tea</p>", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [step], replies: [], model: "", cut_short: true, stopped: "cut_off" }];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const stopped = page.locator("#body .dstopped");
  await expect(stopped).toContainText("Cut off by a server restart");
  await expect(stopped.getByRole("button", { name: "Retry" })).toBeVisible();
  expect(pageErrors(page)).toEqual([]);
});

test("agents show as one card with their model, and stop from it", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "agentEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(command, args);
    };
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  await page.locator("#ask").fill("Compare two things");
  await page.locator("#ask").press("Enter");
  await page.waitForFunction(() => Reflect.has(window, "agentEvent"));
  await page.evaluate(() => {
    const emit = Reflect.get(window, "agentEvent") as (event: unknown) => void;
    emit({ kind: "started", run_id: "run-1" });
    for (const [id, title, model] of [["a1", "Check travel card terms", "anthropic/claude-sonnet-5.6"], ["a2", "Compare cards with no foreign exchange fee across every bank in the list", "openai/gpt-6.3-astra"]]) {
      emit({ kind: "tool_started", call_id: id, name: "spawn_agent", description: title, parent: null });
      emit({ kind: "agent_started", call_id: id, model, task: `${title}. Use official terms and be concise.` });
    }
    emit({ kind: "tool_started", call_id: "a1::c1", name: "web_search", description: "Searching the official terms", parent: "a1" });
  });

  const card = page.locator(".dteam");
  await expect(card).toContainText("2 agents");
  await expect(card).toContainText("Searching the web");
  await expect(card.locator(".model").first()).toContainText("Sonnet");
  await expect(card.getByRole("button", { name: "Stop all" })).toBeVisible();
  await card.locator(".dteam-open").first().click();
  await expect(card.locator(".task")).toContainText("Use official terms");
  await page.emulateMedia({ colorScheme: "dark" });
  await card.screenshot({ path: "test-results/agents.png" });
  expect(await pageErrors(page)).toEqual([]);
});

test("an agent counts the calls the server left out", async ({ page }) => {
  const call = { kind: "tool", name: "run_command", label: "Running ls on the server", success: true, route: null, file: null, images: [], products: null, cards: null, chart: null, output: "", arguments: null, agent: null };
  const agent = { ...call, name: "spawn_agent", label: "Build a server", agent: { task: "Build it", title: "Build a server", model: null, ms: 1000, state: "done", summary: "Built.", steps: [call, call], dropped: 9 } };
  const history = [{ role: "user", text: "Build", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [agent, { kind: "text", html: "<p>Done.</p>" }], replies: [], model: "" }];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const row = page.locator(".dteam-row");
  await expect(row).toContainText("11 steps");
  await row.locator(".dteam-open").click();
  await expect(row).toContainText("9 earlier steps not kept");
  expect(await pageErrors(page)).toEqual([]);
});

for (const [name, width] of [["wide", 900], ["narrow", 420]] as const) test(`agents read back from an older server, ${name}`, async ({ page }) => {
  await page.setViewportSize({ width, height: 700 });
  await page.emulateMedia({ colorScheme: "dark" });
  // No title, model or time: what a server from before them kept.
  const step = (task: string, state: string, summary: string) => ({ kind: "tool", name: "spawn_agent", label: null, success: state === "done", route: null, file: null, images: [], products: null, cards: null, chart: null, output: "", arguments: null, agent: { task, state, summary, steps: [] } });
  const long = "Compare every card with no foreign exchange fee across all of the banks in the list, using official terms";
  const turn = (steps: unknown[]) => [{ role: "user", text: "Compare", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [...steps, { kind: "text", html: "<p>Done.</p>" }], replies: [], model: "" }];
  const history = [...turn([step(long, "done", long), step("Check terms", "done", "No fee.")]), ...turn([step(long, "failed", `The agent failed: ${long}.`), step("Check terms", "stopped", "")])];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const cards = page.locator(".dteam");
  await expect(cards).toHaveCount(2);
  await expect(cards.first().locator(".dteam-row")).toHaveCount(0);
  await expect(cards.last().locator(".dteam-row")).toHaveCount(2);
  await page.screenshot({ path: `test-results/agents-${name}.png` });
  expect(await pageErrors(page)).toEqual([]);
});
