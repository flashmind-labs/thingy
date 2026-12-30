import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const uploadSession = {
  id: "chat-upload",
  title: "Upload progress",
  pinned: false,
  updated_at: Date.now(),
  snippet: null,
};

const plainSession = {
  id: "chat-plain",
  title: "Quick question",
  pinned: false,
  updated_at: Date.now() - 1000,
  snippet: null,
};

const hourlyRoutine = {
  id: "cron-upload",
  label: "Check upload progress",
  prompt: "Check how many files finished uploading and tell the user if stalled.",
  schedule: "0 * * * *",
  enabled: true,
  created_at: "2026-12-21T10:00:00Z",
  run_once: false,
  last_run_at: null,
  next_run_at: "2026-12-21T12:00:00Z",
  chat_id: "chat-upload",
};

const otherRoutine = {
  id: "cron-other",
  label: "Morning digest",
  prompt: "Summarize mail",
  schedule: "0 8 * * *",
  enabled: true,
  created_at: "2026-12-21T08:00:00Z",
  run_once: false,
  last_run_at: null,
  next_run_at: "2026-12-22T08:00:00Z",
  chat_id: "chat-digest",
};

const sessionHistory: unknown[] = [];

test("a chat with an attached routine shows the header pill and supports pause, run, edit, and delete", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, {
    list_sessions: [uploadSession, plainSession],
    open_session: sessionHistory,
    session_agents: [],
    session_files: [],
    session_sources: [],
    list_bots: [], list_crons: [hourlyRoutine, otherRoutine],
    toggle_cron: false,
    run_cron: "chat-upload",
    delete_cron: null,
  });

  // Open the chat with an attached routine.
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-upload" } }));

  const pill = page.locator(".rt-pill");
  await expect(pill).toBeVisible();
  await expect(pill).toHaveClass(/live/);
  await expect(pill).toContainText("Every hour");

  // Open the popover and inspect details.
  await pill.click();
  const pop = page.getByRole("dialog", { name: "Chat routines" });
  await expect(pop).toContainText("Routine in this chat");
  await expect(pop).toContainText("Check upload progress");
  await expect(pop).not.toContainText("Morning digest");

  // Pause updates the routine and pill state.
  await page.evaluate(list => window.__navigation.respond("list_crons", list), [{ ...hourlyRoutine, enabled: false }, otherRoutine]);
  await pop.getByRole("button", { name: "Pause" }).click();
  await expect(pill).toContainText("Every hour · Paused");
  await expect(pill).not.toHaveClass(/live/);
  await expect(pop.getByRole("button", { name: "Resume" })).toBeVisible();

  // Run now closes the popover and invokes run_cron.
  await pop.getByRole("button", { name: "Run now" }).click();
  await expect(pop).toHaveCount(0);
  const runCalls = await page.evaluate(() => window.__navigation.calls().filter(c => c.command === "run_cron"));
  expect(runCalls).toHaveLength(1);
  expect(runCalls[0].args).toEqual({ id: "cron-upload" });

  // Edit opens the routine editor and Cancel returns to the chat.
  await pill.click();
  await page.getByRole("dialog", { name: "Chat routines" }).getByRole("button", { name: "Edit" }).click();
  await expect(page.locator("#nrlabel")).toBeVisible();
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(pill).toBeVisible();

  // Delete asks for confirmation and hides the pill once confirmed.
  await pill.click();
  const deletePop = page.getByRole("dialog", { name: "Chat routines" });
  await deletePop.getByRole("button", { name: "Delete" }).click();
  await page.evaluate(list => window.__navigation.respond("list_crons", list), [otherRoutine]);
  await deletePop.getByRole("button", { name: "Delete routine" }).click();
  await expect(pill).toHaveCount(0);
  await expect(page.locator("#chat-routines")).toBeHidden();

  expect(errors).toEqual([]);
});

test("running a routine on an open chat shows the separator and live progress immediately, then reconciles on finish", async ({ page }) => {
  const errors = pageErrors(page);
  const prior = [
    { role: "user", text: "Keep an eye on the upload", html: "<p>Keep an eye on the upload</p>", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", at: 2, steps: [{ kind: "text", html: "<p>Will check every hour.</p>" }], replies: [], model: "" },
  ];
  await openDesktop(page, {
    list_sessions: [uploadSession],
    open_session: prior,
    session_agents: [],
    session_files: [],
    session_sources: [],
    list_bots: [],
    list_crons: [hourlyRoutine],
    run_cron: "chat-upload",
    active_run: null,
  });

  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "follow_run" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        let resolveRun: (() => void) | null = null;
        const done = new Promise<void>(resolve => { resolveRun = resolve; });
        Reflect.set(window, "routineEvent", (event: unknown) => {
          if (typeof channel.onmessage === "function") channel.onmessage(event);
          if (event && typeof event === "object" && "kind" in event && event.kind === "finished") resolveRun?.();
        });
        return done as Promise<T>;
      }
      return invoke<T>(command, args);
    };
  });

  // Open the chat and trigger Run now from the header pill.
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-upload" } }));
  await expect(page.locator(".turn .dsystem")).toHaveCount(0);

  await page.evaluate(() => {
    window.__navigation.respond("active_run", { id: "run-routine-1", scheduled: "Check upload progress" });
  });
  await page.locator(".rt-pill").click();
  await page.getByRole("dialog", { name: "Chat routines" }).getByRole("button", { name: "Run now" }).click();

  // Separator and live work appear immediately before the run finishes.
  const separator = page.locator(".turn .dsystem");
  await expect(separator).toHaveText("Check upload progress");
  await expect(page.locator(".dlive .lb")).toHaveText("Thinking");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "routineEvent"))).toBe("function");

  // Stream live thinking, tool execution, and text under the separator.
  const send = (event: unknown) => page.evaluate(value => Reflect.get(window, "routineEvent")(value), event);
  await send({ kind: "started", run_id: "run-routine-1", session_id: "chat-upload" });
  await send({ kind: "reasoning", delta: "Checking upload status." });
  await send({ kind: "tool_started", call_id: "call-1", name: "run_command", description: "Checking upload queue", parent: null });
  await expect(page.locator(".tools .tool.row")).toContainText("upload queue");
  await send({ kind: "tool_result", call_id: "call-1", name: "run_command", success: true, parent: null, agent: null, output: "done", file: null, images: [], products: null, cards: null, chart: null, choice: null });
  await send({ kind: "text", segment: 0, html: "<p>All uploads finished.</p>" });
  await expect(page.locator(".turn").last().locator(".dcoderen.agent")).toHaveText("All uploads finished.");

  // Server updates history before RunFinished arrives, and RunFinished reconciles cleanly.
  const saved = [
    ...prior,
    { role: "scheduled", label: "Check upload progress" },
    { role: "assistant", at: 3, steps: [{ kind: "text", html: "<p>All uploads finished.</p>" }], replies: [], model: "" },
  ];
  await page.evaluate(data => {
    window.__navigation.respond("open_session", data);
    window.__navigation.respond("active_run", null);
    window.__navigation.emit("sessions-changed", "chat-upload");
  }, saved);
  await send({ kind: "finished", status: "completed" });
  await expect(separator).toHaveText("Check upload progress");
  await expect(page.locator(".turn").last().locator(".dcoderen.agent")).toHaveText("All uploads finished.");
  await expect(page.locator(".dlive")).toHaveCount(0);

  // A silent routine run that saves nothing disappears cleanly when history refreshes.
  await page.evaluate(() => {
    window.__navigation.respond("active_run", { id: "run-routine-2", scheduled: "Check upload progress" });
    window.__navigation.emit("sessions-changed", "chat-upload");
  });
  await expect(page.locator(".turn .dsystem")).toHaveCount(2);
  await page.evaluate(() => {
    window.__navigation.respond("active_run", null);
    window.__navigation.emit("sessions-changed", "chat-upload");
  });
  await send({ kind: "finished", status: "completed" });
  await expect(page.locator(".turn .dsystem")).toHaveCount(1);

  expect(errors).toEqual([]);
});


const botSettings = { list_grants: [], list_apps: [], list_mcp_servers: [], owner_models: { choices: [], jobs: [], chat: { model: "example" }, suggested: [] }, list_crons: [] };

const planner = {
  id: "planner", name: "Planner", enabled: true, avatar_color: "mint",
  description: "", instructions: "", model: null, apps: [], mcp_servers: [], builtin_tools: ["memory"],
  memories: {},
};

test("bot settings start with assistant memory on and let the user opt out", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { ...botSettings, create_bot: { id: "planner", name: "Planner", builtin_tools: ["web"] } }, "simple");
  await page.getByRole("button", { name: "New bot", exact: true }).click();
  const access = page.getByRole("checkbox", { name: "Read assistant memory" });
  await expect(access).toBeChecked();
  await access.uncheck();
  await page.getByLabel("Bot name").fill("Planner");
  await page.getByRole("button", { name: /^Create/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls()
    .find(call => call.command === "create_bot")?.args.builtinTools)).toEqual(["web"]);
  expect(errors).toEqual([]);
});

test("bot settings save private notes and limit routine threads to this bot", async ({ page }) => {
  const errors = pageErrors(page);
  const bot = { ...planner, memories: { format: "Use lists", day: "Friday" } };
  const chat = { id: "week", title: "Weekly plan", bot_id: bot.id, updated_at: 1, pinned: true };
  await openDesktop(page, {
    ...botSettings, list_bots: [bot], update_bot: bot, open_session: [],
    session_agents: [], session_files: [], session_sources: [],
    list_sessions: [chat, { ...chat, id: "other", title: "Other chat", bot_id: "other" }],
  }, "simple");
  await page.locator(".cc-bot-open").click();
  await page.getByRole("button", { name: "Configure" }).click();
  await page.getByText("Private memories (2)").click();
  await page.getByLabel("format", { exact: true }).fill("Use tables");
  await page.getByRole("button", { name: "Delete memory day" }).click();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls()
    .find(call => call.command === "update_bot")?.args.memoryEdit))
    .toEqual({ previous: bot.memories, notes: { format: "Use tables" } });

  await page.getByRole("button", { name: "Configure" }).click();
  await page.getByText("More options", { exact: true }).click();
  await page.getByRole("button", { name: "+ Add routine" }).click();
  const threads = page.getByRole("combobox", { name: "Thread" });
  await expect(threads.locator("option")).toHaveText(["One dedicated thread", "New thread every run", "Weekly plan"]);
  await threads.selectOption(chat.id);
  await page.locator("#nrprompt").fill("Review plans");
  await page.getByRole("button", { name: /^Create/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls()
    .find(call => call.command === "create_cron")?.args.thread)).toEqual({ kind: "existing", chat: chat.id });
  expect(errors).toEqual([]);
});

test("an existing bot routine can start a new thread on every run", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, {
    list_sessions: [{ ...uploadSession, bot_id: planner.id }],
    open_session: sessionHistory, session_agents: [], session_files: [], session_sources: [],
    ...botSettings, list_bots: [planner], list_crons: [{ ...hourlyRoutine, bot_id: planner.id }],
    update_cron: null,
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-upload" } }));
  await page.getByRole("button", { name: "Configure" }).click();
  await page.getByText("More options", { exact: true }).click();
  await page.locator(".bot-routine-row").getByRole("button", { name: "Edit" }).click();
  await page.getByRole("combobox", { name: "Thread" }).selectOption("fresh");
  await page.getByRole("button", { name: /^Save/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls()
    .find(call => call.command === "update_cron")?.args))
    .toMatchObject({ id: hourlyRoutine.id, botId: planner.id, thread: { kind: "fresh" } });
  expect(errors).toEqual([]);
});
