import { expect, test } from "@playwright/test";
import { captureRun, openDesktop, runEvents } from "./harness.ts";

const user = { role: "user", text: "Copy the plans", html: "", at: 1, images: [], model: "", thinking: "" };
const call = (label: string) => ({ kind: "tool", name: "mcp_storage", label, call_id: label, success: true, route: null, shown: null, agent: null, output: "", arguments: null, images: [], file: null, products: null, cards: null, chart: null, choice: null, code_agent: null });
const reply = (...steps: object[]) => ({ role: "assistant", at: 2, steps, replies: [], model: "", cut_short: false, stopped: null });
const card = { role: "approval", query_id: "q1", app: "Storage", action: "rename", fields: [], arguments: "{}" };
const chat = "chat-example";

test("a card answered on another device goes, and the chat follows the reply it let go on", async ({ page }) => {
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    open_session: [user, reply(call("List")), card], session_agents: [], session_files: [], session_sources: [], active_run: null,
  });
  await page.evaluate(id => window.__navigation.open({ chat: { session: id } }), chat);
  await expect(page.locator(".dcard")).toContainText("rename?");

  // News that leaves the question waiting keeps its card.
  await page.evaluate(id => window.__navigation.emit("sessions-changed", id), chat);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "open_session").length)).toBeGreaterThan(1);
  await expect(page.locator(".dcard")).toContainText("rename?");

  // The phone allows it: the server drops the question and the run goes on.
  await page.evaluate(({ turns, id }) => {
    window.__navigation.respond("open_session", turns);
    window.__navigation.respond("active_run", { id: "run-2", scheduled: null });
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command !== "follow_run") return invoke<T>(command, args);
      const channel = args?.onEvent;
      if (channel && typeof channel === "object" && "onmessage" in channel && typeof channel.onmessage === "function")
        channel.onmessage({ kind: "text", segment: 0, html: "<p>All renamed</p>" });
      return new Promise<T>(() => {});
    };
    window.__navigation.emit("sessions-changed", id);
  }, { turns: [user, reply(call("List"), call("Rename"))], id: chat });

  await expect(page.locator(".dcard")).toHaveCount(0);
  await expect(page.locator("#body")).toContainText("All renamed");
  await expect(page.locator("#body").getByText("Copy the plans", { exact: true })).toHaveCount(1);
});

test("allowing a call on a reopened chat leaves its saved thoughts untimed", async ({ page }) => {
  const thought = { kind: "thinking", text: "Checking the plans" };
  await openDesktop(page, { open_session: [user, reply(thought, call("List"), thought), card], session_agents: [], session_files: [], session_sources: [], active_run: null });
  await page.evaluate(id => window.__navigation.open({ chat: { session: id } }), chat);
  await captureRun(page, "answer_approval");
  await page.locator(".dcard").getByRole("button", { name: /^Allow(?! in)/ }).click();
  const send = await runEvents(page);
  await send({ kind: "reasoning", delta: "Renaming them now" });
  await send({ kind: "tool_started", call_id: "c2", name: "mcp_storage", description: "Rename", parent: null });

  // Only the new thought is timed, so the total is seconds, not years.
  await expect(page.locator("#body")).toContainText(/Thought( for 1s)? · Used 2 app tools/);
});
